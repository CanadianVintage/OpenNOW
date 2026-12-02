//! Presentation of DRM_FORMAT_NV15 frames, the packed 10-bit 4:2:0 layout the
//! RK3588's H.265 decoder (rkvdec, VDPU381) writes for Main 10 streams.
//!
//! Vulkan has no format for NV15's four-samples-in-five-bytes packing, so the
//! frame is imported as a storage buffer and a small compute shader unpacks
//! each plane into P010 layout (one 16-bit word per sample, value in the top
//! ten bits). That staging buffer is then copied into R16 and R16G16 images,
//! which the shared YUV conversion pass samples exactly like P010 input.

use std::time::Duration;

use super::sand::{ImportedBuffer, import_buffer};
use super::*;

pub(super) const DRM_FORMAT_NV15: u32 = u32::from_le_bytes(*b"NV15");
const DRM_FORMAT_MOD_LINEAR: u64 = 0;
const UNPACK_SHADER: &[u8] = include_bytes!("../../shaders/nv15_unpack.comp.spv");
/// Must match `local_size_x` in `shaders/nv15_unpack.comp`.
const WORKGROUP_WIDTH: u32 = 64;
/// Bytes per NV15 group of four samples.
const GROUP_BYTES: u64 = 5;
/// Bytes per group once unpacked to four 16-bit samples.
const UNPACKED_GROUP_BYTES: u64 = 8;

pub(super) fn is_nv15(frame: &DmaBufFrame) -> bool {
    frame
        .layers
        .iter()
        .any(|layer| layer.format == DRM_FORMAT_NV15)
}

fn invalid(message: &str) -> Error {
    Error::InvalidFormat(format!("NV15 DMA-BUF: {message}"))
}

/// Push constants of `nv15_unpack.comp`, one set per plane.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlaneUnpack {
    source_offset: u32,
    source_pitch: u32,
    destination_offset: u32,
    destination_pitch: u32,
    groups_per_row: u32,
    rows: u32,
}

impl PlaneUnpack {
    fn bytes(&self) -> [u8; 24] {
        let mut bytes = [0; 24];
        for (chunk, value) in bytes.chunks_exact_mut(4).zip([
            self.source_offset,
            self.source_pitch,
            self.destination_offset,
            self.destination_pitch,
            self.groups_per_row,
            self.rows,
        ]) {
            chunk.copy_from_slice(&value.to_ne_bytes());
        }
        bytes
    }
}

/// Where both planes live in the source object and in the unpacked staging
/// buffer. The staging layout depends only on the picture size, so it is the
/// same for every frame a slot sees at that size.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Nv15Layout {
    object: usize,
    planes: [PlaneUnpack; 2],
    /// Bytes of the source object the shader may read, rounded up to whole
    /// 32-bit words.
    source_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StagingLayout {
    /// Unpacked plane extents: (texels per row in the buffer, image width, image height).
    luma: (u32, u32, u32),
    chroma: (u32, u32, u32),
    chroma_offset: u64,
    size: u64,
    luma_groups: u32,
    chroma_groups: u32,
}

impl StagingLayout {
    fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(invalid("zero-sized picture"));
        }
        let chroma_width = width.div_ceil(2);
        let chroma_height = height.div_ceil(2);
        // Luma rows hold `width` samples; chroma rows hold Cb/Cr pairs, so
        // twice the chroma width. Each is padded to whole groups of four.
        let luma_groups = width.div_ceil(4);
        let chroma_groups = (chroma_width * 2).div_ceil(4);
        let luma_pitch = u64::from(luma_groups) * UNPACKED_GROUP_BYTES;
        let chroma_pitch = u64::from(chroma_groups) * UNPACKED_GROUP_BYTES;
        let chroma_offset = luma_pitch * u64::from(height);
        let size = chroma_offset + chroma_pitch * u64::from(chroma_height);
        if size > u64::from(u32::MAX) {
            return Err(invalid("unpacked frame exceeds 4 GiB"));
        }
        Ok(Self {
            // R16 texels are one sample; R16G16 texels are one Cb/Cr pair.
            luma: (luma_groups * 4, width, height),
            chroma: (chroma_groups * 2, chroma_width, chroma_height),
            chroma_offset,
            size,
            luma_groups,
            chroma_groups,
        })
    }
}

impl Nv15Layout {
    fn new(frame: &DmaBufFrame, format: crate::StreamFormat) -> Result<Self> {
        frame.validate()?;
        format.validate()?;
        if format.pixel_format != PixelFormat::P010 {
            return Err(invalid("NV15 frames must be described as 10-bit 4:2:0"));
        }
        let [layer] = frame.layers.as_slice() else {
            return Err(invalid("expected one NV15 layer"));
        };
        if layer.format != DRM_FORMAT_NV15 {
            return Err(invalid("expected the NV15 fourcc"));
        }
        let [luma, chroma] = layer.planes.as_slice() else {
            return Err(invalid("expected exactly two planes"));
        };
        if luma.object_index != chroma.object_index {
            return Err(invalid("luma and chroma must share one DMA-BUF object"));
        }
        let object = frame
            .objects
            .get(luma.object_index)
            .ok_or_else(|| invalid("plane references a missing object"))?;
        if object.format_modifier != DRM_FORMAT_MOD_LINEAR {
            return Err(invalid("only the linear modifier is supported"));
        }
        let staging = StagingLayout::new(format.width, format.height)?;
        let mut planes = Vec::with_capacity(2);
        let mut ranges = Vec::with_capacity(2);
        let mut source_end = 0u64;
        for (plane, groups, rows, destination_offset, destination_pitch) in [
            (
                luma,
                staging.luma_groups,
                format.height,
                0,
                u64::from(staging.luma_groups) * UNPACKED_GROUP_BYTES,
            ),
            (
                chroma,
                staging.chroma_groups,
                format.height.div_ceil(2),
                staging.chroma_offset,
                u64::from(staging.chroma_groups) * UNPACKED_GROUP_BYTES,
            ),
        ] {
            let row_bytes = u64::from(groups) * GROUP_BYTES;
            let pitch = plane.pitch as u64;
            if pitch < row_bytes {
                return Err(invalid("pitch is shorter than one packed row"));
            }
            let start = plane.offset as u64;
            let end = (u64::from(rows) - 1)
                .checked_mul(pitch)
                .and_then(|bytes| bytes.checked_add(start))
                .and_then(|bytes| bytes.checked_add(row_bytes))
                .ok_or_else(|| invalid("plane size overflow"))?;
            if end > object.size as u64 {
                return Err(invalid("plane exceeds the DMA-BUF object"));
            }
            source_end = source_end.max(end);
            ranges.push((start, end));
            let narrow = |value: u64, what: &str| {
                u32::try_from(value).map_err(|_| invalid(&format!("{what} exceeds 32 bits")))
            };
            planes.push(PlaneUnpack {
                source_offset: narrow(start, "plane offset")?,
                source_pitch: narrow(pitch, "plane pitch")?,
                destination_offset: narrow(destination_offset, "unpacked offset")?,
                destination_pitch: narrow(destination_pitch, "unpacked pitch")?,
                groups_per_row: groups,
                rows,
            });
        }
        if ranges[0].0 < ranges[1].1 && ranges[1].0 < ranges[0].1 {
            return Err(invalid("luma and chroma planes overlap"));
        }
        Ok(Self {
            object: luma.object_index,
            planes: planes.try_into().expect("two planes"),
            source_size: source_end.next_multiple_of(4),
        })
    }
}

pub struct ImportedNv15Frame {
    buffer: ImportedBuffer,
    layout: Nv15Layout,
    pub(super) source: Arc<DecodedVideoFrame>,
}

impl std::fmt::Debug for ImportedNv15Frame {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImportedNv15Frame")
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

fn check_storage_range(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    size: u64,
) -> Result<()> {
    let limit = unsafe { instance.get_physical_device_properties(physical) }
        .limits
        .max_storage_buffer_range;
    if size > u64::from(limit) {
        return Err(Error::unavailable(
            Subsystem::Vulkan,
            format!("NV15 unpacking needs a {size}-byte storage buffer; the device allows {limit}"),
        ));
    }
    Ok(())
}

pub(super) fn import(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    device: &ash::Device,
    source: Arc<DecodedVideoFrame>,
) -> Result<ImportedNv15Frame> {
    let frame = source.dmabuf.as_ref().expect("DMA-BUF checked");
    let layout = Nv15Layout::new(frame, source.format)?;
    super::sand::wait_ready(frame, Duration::ZERO)?;
    check_storage_range(instance, physical, layout.source_size)?;
    let mut properties = vk::ExternalBufferProperties::default();
    unsafe {
        instance.get_physical_device_external_buffer_properties(
            physical,
            &vk::PhysicalDeviceExternalBufferInfo::default()
                .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
                .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT),
            &mut properties,
        );
    }
    if !properties
        .external_memory_properties
        .external_memory_features
        .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
    {
        return Err(Error::unavailable(
            Subsystem::Vulkan,
            "Vulkan device cannot import NV15 DMA-BUF as a storage buffer",
        ));
    }
    let buffer = import_buffer(
        instance,
        physical,
        device,
        &frame.objects[layout.object],
        layout.source_size,
        vk::BufferUsageFlags::STORAGE_BUFFER,
    )?;
    Ok(ImportedNv15Frame {
        buffer,
        layout,
        source,
    })
}

/// Per-slot unpacking resources: the compute pipeline, the staging buffer the
/// shader writes and the two plane images the conversion pass samples.
pub(super) struct Nv15Images {
    device: ash::Device,
    staging: StagingLayout,
    staging_buffer: vk::Buffer,
    staging_memory: vk::DeviceMemory,
    planes: [GpuImage; 2],
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    initialized: bool,
}

impl Nv15Images {
    pub(super) fn new(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        device: &ash::Device,
        queue_family: u32,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let families = unsafe { instance.get_physical_device_queue_family_properties(physical) };
        if !families
            .get(queue_family as usize)
            .is_some_and(|family| family.queue_flags.contains(vk::QueueFlags::COMPUTE))
        {
            return Err(Error::unavailable(
                Subsystem::Vulkan,
                "NV15 unpacking needs a compute-capable render queue",
            ));
        }
        let staging = StagingLayout::new(width, height)?;
        check_storage_range(instance, physical, staging.size)?;
        let mut images = Self {
            device: device.clone(),
            staging,
            staging_buffer: vk::Buffer::null(),
            staging_memory: vk::DeviceMemory::null(),
            planes: [
                GpuImage {
                    image: vk::Image::null(),
                    memory: vk::DeviceMemory::null(),
                    view: vk::ImageView::null(),
                },
                GpuImage {
                    image: vk::Image::null(),
                    memory: vk::DeviceMemory::null(),
                    view: vk::ImageView::null(),
                },
            ],
            shader: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            initialized: false,
        };
        // On any failure below, `images` is dropped and Drop releases whatever
        // was created so far (Vulkan ignores null handles).
        for (index, (format, (_, plane_width, plane_height))) in [
            (vk::Format::R16_UNORM, staging.luma),
            (vk::Format::R16G16_UNORM, staging.chroma),
        ]
        .into_iter()
        .enumerate()
        {
            let properties =
                unsafe { instance.get_physical_device_format_properties(physical, format) };
            let required = vk::FormatFeatureFlags::TRANSFER_DST
                | vk::FormatFeatureFlags::SAMPLED_IMAGE
                | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR;
            if !properties.optimal_tiling_features.contains(required) {
                return Err(Error::unavailable(
                    Subsystem::Vulkan,
                    format!(
                        "NV15 unpacking requires {format:?} transfer destination and linear sampling support"
                    ),
                ));
            }
            images.planes[index] = create_gpu_image(
                instance,
                physical,
                device,
                plane_width,
                plane_height,
                format,
                vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
            )?;
        }
        unsafe { images.create_staging(instance, physical)? };
        unsafe { images.create_pipeline()? };
        Ok(images)
    }

    unsafe fn create_staging(
        &mut self,
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
    ) -> Result<()> {
        let device = &self.device;
        self.staging_buffer = unsafe {
            device.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(self.staging.size)
                    .usage(
                        vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
                    )
                    .sharing_mode(vk::SharingMode::EXCLUSIVE),
                None,
            )
        }
        .map_err(|error| vk_error("create NV15 staging buffer", error))?;
        let requirements = unsafe { device.get_buffer_memory_requirements(self.staging_buffer) };
        let memory_type = find_memory_type(
            instance,
            physical,
            requirements.memory_type_bits,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )
        .or_else(|_| {
            find_memory_type(
                instance,
                physical,
                requirements.memory_type_bits,
                vk::MemoryPropertyFlags::empty(),
            )
        })?;
        self.staging_memory = unsafe {
            device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(memory_type),
                None,
            )
        }
        .map_err(|error| vk_error("allocate NV15 staging memory", error))?;
        unsafe { device.bind_buffer_memory(self.staging_buffer, self.staging_memory, 0) }
            .map_err(|error| vk_error("bind NV15 staging memory", error))
    }

    unsafe fn create_pipeline(&mut self) -> Result<()> {
        let device = &self.device;
        let code = ash::util::read_spv(&mut Cursor::new(UNPACK_SHADER))
            .map_err(|error| Error::backend(Subsystem::Vulkan, error.to_string()))?;
        self.shader = unsafe {
            device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)
        }
        .map_err(|error| vk_error("create NV15 unpack shader", error))?;
        let bindings = [0, 1].map(|binding| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(binding)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        });
        self.set_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )
        }
        .map_err(|error| vk_error("create NV15 descriptor layout", error))?;
        let push_constants = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(std::mem::size_of::<PlaneUnpack>() as u32)];
        let set_layouts = [self.set_layout];
        self.pipeline_layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&push_constants),
                None,
            )
        }
        .map_err(|error| vk_error("create NV15 pipeline layout", error))?;
        let pipelines = unsafe {
            device.create_compute_pipelines(
                vk::PipelineCache::null(),
                &[vk::ComputePipelineCreateInfo::default()
                    .stage(
                        vk::PipelineShaderStageCreateInfo::default()
                            .stage(vk::ShaderStageFlags::COMPUTE)
                            .module(self.shader)
                            .name(c"main"),
                    )
                    .layout(self.pipeline_layout)],
                None,
            )
        }
        .map_err(|(_, error)| vk_error("create NV15 unpack pipeline", error))?;
        self.pipeline = pipelines[0];
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(2)];
        self.pool = unsafe {
            device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(1)
                    .pool_sizes(&sizes),
                None,
            )
        }
        .map_err(|error| vk_error("create NV15 descriptor pool", error))?;
        self.set = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.pool)
                    .set_layouts(&set_layouts),
            )
        }
        .map_err(|error| vk_error("allocate NV15 descriptor set", error))?[0];
        Ok(())
    }

    pub(super) fn views(&self) -> (vk::ImageView, vk::ImageView) {
        (self.planes[0].view, self.planes[1].view)
    }

    /// Records the unpack and plane copies into `command`. The caller's slot
    /// rotation guarantees the previous frame recorded on these resources has
    /// finished on the GPU before this one is recorded.
    pub(super) fn record(
        &mut self,
        device: &ash::Device,
        command: vk::CommandBuffer,
        family: u32,
        frame: &ImportedNv15Frame,
    ) -> Result<()> {
        self.record_buffers(device, command, Some(family), frame, frame.buffer.buffer)
    }

    /// `ownership` is the render queue family that takes the decoder's buffer
    /// from the foreign (V4L2) family and hands it back; `None` skips the
    /// transfer for buffers this device allocated itself.
    fn record_buffers(
        &mut self,
        device: &ash::Device,
        command: vk::CommandBuffer,
        ownership: Option<u32>,
        frame: &ImportedNv15Frame,
        source: vk::Buffer,
    ) -> Result<()> {
        let (foreign, family) = match ownership {
            Some(family) => (vk::QUEUE_FAMILY_FOREIGN_EXT, family),
            None => (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
        };
        if frame.layout.planes[0].groups_per_row != self.staging.luma_groups
            || frame.layout.planes[0].rows != self.staging.luma.2
            || frame.layout.planes[1].rows != self.staging.chroma.2
        {
            return Err(invalid(
                "frame size differs from the slot's unpack resources",
            ));
        }
        let source_info = [vk::DescriptorBufferInfo::default()
            .buffer(source)
            .offset(0)
            .range(frame.layout.source_size)];
        let staging_info = [vk::DescriptorBufferInfo::default()
            .buffer(self.staging_buffer)
            .offset(0)
            .range(self.staging.size)];
        unsafe {
            device.update_descriptor_sets(
                &[
                    vk::WriteDescriptorSet::default()
                        .dst_set(self.set)
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&source_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(self.set)
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&staging_info),
                ],
                &[],
            );
            // Take the decoder's buffer from the foreign (V4L2) queue family and
            // make the staging buffer's previous copy finish before rewriting it.
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[
                    vk::BufferMemoryBarrier::default()
                        .src_queue_family_index(foreign)
                        .dst_queue_family_index(family)
                        .src_access_mask(vk::AccessFlags::empty())
                        .dst_access_mask(vk::AccessFlags::SHADER_READ)
                        .buffer(source)
                        .size(vk::WHOLE_SIZE),
                    vk::BufferMemoryBarrier::default()
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                        .dst_access_mask(vk::AccessFlags::SHADER_WRITE)
                        .buffer(self.staging_buffer)
                        .size(vk::WHOLE_SIZE),
                ],
                &[],
            );
            device.cmd_bind_pipeline(command, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            device.cmd_bind_descriptor_sets(
                command,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                &[self.set],
                &[],
            );
            for plane in &frame.layout.planes {
                device.cmd_push_constants(
                    command,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    &plane.bytes(),
                );
                device.cmd_dispatch(
                    command,
                    plane.groups_per_row.div_ceil(WORKGROUP_WIDTH),
                    plane.rows,
                    1,
                );
            }
            let to_transfer = self
                .planes
                .iter()
                .map(|image| {
                    vk::ImageMemoryBarrier::default()
                        .old_layout(if self.initialized {
                            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                        } else {
                            vk::ImageLayout::UNDEFINED
                        })
                        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .src_access_mask(if self.initialized {
                            vk::AccessFlags::SHADER_READ
                        } else {
                            vk::AccessFlags::empty()
                        })
                        .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                        .image(image.image)
                        .subresource_range(image_color_range())
                })
                .collect::<Vec<_>>();
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[vk::BufferMemoryBarrier::default()
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .buffer(self.staging_buffer)
                    .size(vk::WHOLE_SIZE)],
                &to_transfer,
            );
            for (image, (offset, (row_texels, width, height))) in self.planes.iter().zip([
                (0, self.staging.luma),
                (self.staging.chroma_offset, self.staging.chroma),
            ]) {
                device.cmd_copy_buffer_to_image(
                    command,
                    self.staging_buffer,
                    image.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[vk::BufferImageCopy::default()
                        .buffer_offset(offset)
                        .buffer_row_length(row_texels)
                        .image_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .layer_count(1),
                        )
                        .image_extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })],
                );
            }
            let to_shader = self
                .planes
                .iter()
                .map(|image| {
                    vk::ImageMemoryBarrier::default()
                        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                        .dst_access_mask(vk::AccessFlags::SHADER_READ)
                        .image(image.image)
                        .subresource_range(image_color_range())
                })
                .collect::<Vec<_>>();
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_shader,
            );
            // Hand the decoder's buffer back to V4L2 once the shader has read it.
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[vk::BufferMemoryBarrier::default()
                    .src_queue_family_index(family)
                    .dst_queue_family_index(foreign)
                    .src_access_mask(vk::AccessFlags::SHADER_READ)
                    .dst_access_mask(vk::AccessFlags::empty())
                    .buffer(source)
                    .size(vk::WHOLE_SIZE)],
                &[],
            );
        }
        self.initialized = true;
        Ok(())
    }
}

impl Drop for Nv15Images {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_pipeline(self.pipeline, None);
            self.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_shader_module(self.shader, None);
            self.device.destroy_buffer(self.staging_buffer, None);
            self.device.free_memory(self.staging_memory, None);
            for image in &self.planes {
                self.device.destroy_image_view(image.view, None);
                self.device.destroy_image(image.image, None);
                self.device.free_memory(image.memory, None);
            }
        }
    }
}

/// Packs 10-bit samples into NV15 bytes, four samples per five bytes. Used by
/// the tests to build decoder-shaped input.
#[cfg(test)]
fn pack_nv15_row(samples: &[u16], row: &mut [u8]) {
    for (group, chunk) in samples.chunks(4).enumerate() {
        let mut bits = 0u64;
        for (index, sample) in chunk.iter().enumerate() {
            bits |= u64::from(sample & 0x3ff) << (index * 10);
        }
        row[group * 5..group * 5 + 5].copy_from_slice(&bits.to_le_bytes()[..5]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DmaBufLayer, DmaBufObject, StreamFormat};

    fn p010_format(width: u32, height: u32) -> StreamFormat {
        StreamFormat {
            width,
            height,
            pixel_format: PixelFormat::P010,
            color_range: crate::ColorRange::Limited,
            color_matrix: crate::ColorMatrix::Bt2020,
            color_transfer: crate::ColorTransfer::Pq,
            color_primaries: crate::ColorPrimaries::Bt2020,
            chroma_location: crate::ChromaLocation::Left,
        }
    }

    /// An rkvdec-shaped frame: one linear object, luma then chroma, each row
    /// padded to `pitch` bytes.
    fn fixture(width: u32, height: u32, pitch: usize) -> (DmaBufFrame, StreamFormat) {
        let rows = height as usize;
        let size = pitch * (rows + rows.div_ceil(2));
        (
            DmaBufFrame::new(
                vec![DmaBufObject {
                    fd: 0,
                    size,
                    format_modifier: DRM_FORMAT_MOD_LINEAR,
                }],
                vec![DmaBufLayer {
                    format: DRM_FORMAT_NV15,
                    planes: vec![
                        DmaBufPlane {
                            object_index: 0,
                            offset: 0,
                            pitch,
                        },
                        DmaBufPlane {
                            object_index: 0,
                            offset: pitch * rows,
                            pitch,
                        },
                    ],
                }],
                Arc::new(()),
            ),
            p010_format(width, height),
        )
    }

    #[test]
    fn packing_matches_the_drm_nv15_bit_order() {
        // Y0=0x3ff, Y1=0, Y2=0x155, Y3=0x2aa -> low bits first, little endian.
        let mut row = [0u8; 5];
        pack_nv15_row(&[0x3ff, 0, 0x155, 0x2aa], &mut row);
        let bits = u64::from_le_bytes([row[0], row[1], row[2], row[3], row[4], 0, 0, 0]);
        assert_eq!(bits & 0x3ff, 0x3ff);
        assert_eq!((bits >> 10) & 0x3ff, 0);
        assert_eq!((bits >> 20) & 0x3ff, 0x155);
        assert_eq!((bits >> 30) & 0x3ff, 0x2aa);
    }

    #[test]
    fn layout_describes_both_planes_and_word_rounded_source() {
        let (frame, format) = fixture(3840, 2160, 4800);
        assert!(is_nv15(&frame));
        let layout = Nv15Layout::new(&frame, format).unwrap();
        assert_eq!(layout.object, 0);
        assert_eq!(
            layout.planes[0],
            PlaneUnpack {
                source_offset: 0,
                source_pitch: 4800,
                destination_offset: 0,
                destination_pitch: 3840 * 2,
                groups_per_row: 960,
                rows: 2160,
            }
        );
        assert_eq!(
            layout.planes[1],
            PlaneUnpack {
                source_offset: 4800 * 2160,
                source_pitch: 4800,
                destination_offset: 3840 * 2 * 2160,
                destination_pitch: 3840 * 2,
                groups_per_row: 960,
                rows: 1080,
            }
        );
        assert_eq!(layout.source_size, 4800 * (2160 + 1080));
        let staging = StagingLayout::new(3840, 2160).unwrap();
        assert_eq!(staging.size, 3840 * 2160 * 3);
        assert_eq!(staging.luma, (3840, 3840, 2160));
        assert_eq!(staging.chroma, (1920, 1920, 1080));
    }

    #[test]
    fn odd_widths_round_up_to_whole_groups() {
        // 1366 luma samples need 342 groups; 683 Cb/Cr pairs need 342 too.
        let (frame, format) = fixture(1366, 768, 1728);
        let layout = Nv15Layout::new(&frame, format).unwrap();
        assert_eq!(layout.planes[0].groups_per_row, 342);
        assert_eq!(layout.planes[1].groups_per_row, 342);
        let staging = StagingLayout::new(1366, 768).unwrap();
        assert_eq!(staging.luma, (1368, 1366, 768));
        assert_eq!(staging.chroma, (684, 683, 384));
        assert_eq!(staging.chroma_offset % 8, 0);
    }

    #[test]
    fn layout_rejects_frames_it_cannot_unpack() {
        let (frame, format) = fixture(1920, 1080, 2400);
        let eight_bit = StreamFormat {
            pixel_format: PixelFormat::Nv12,
            color_transfer: crate::ColorTransfer::Sdr,
            color_primaries: crate::ColorPrimaries::Bt709,
            ..format
        };
        assert!(Nv15Layout::new(&frame, eight_bit).is_err());

        let (mut short_pitch, format) = fixture(1920, 1080, 2400);
        short_pitch.layers[0].planes[0].pitch = 2399;
        assert!(Nv15Layout::new(&short_pitch, format).is_err());

        let (mut tiled, format) = fixture(1920, 1080, 2400);
        tiled.objects[0].format_modifier = 1;
        assert!(Nv15Layout::new(&tiled, format).is_err());

        let (mut truncated, format) = fixture(1920, 1080, 2400);
        truncated.objects[0].size -= 1;
        assert!(Nv15Layout::new(&truncated, format).is_err());

        let (mut overlapping, format) = fixture(1920, 1080, 2400);
        overlapping.layers[0].planes[1].offset = 2400;
        assert!(Nv15Layout::new(&overlapping, format).is_err());

        let (mut wrong_fourcc, format) = fixture(1920, 1080, 2400);
        wrong_fourcc.layers[0].format = u32::from_le_bytes(*b"NV12");
        assert!(!is_nv15(&wrong_fourcc));
        assert!(Nv15Layout::new(&wrong_fourcc, format).is_err());
    }

    unsafe fn host_buffer(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        device: &ash::Device,
        size: u64,
        usage: vk::BufferUsageFlags,
    ) -> ImportedBuffer {
        unsafe {
            let buffer = device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(size)
                        .usage(usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .unwrap();
            let requirements = device.get_buffer_memory_requirements(buffer);
            let memory_type = find_memory_type(
                instance,
                physical,
                requirements.memory_type_bits,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            )
            .unwrap();
            let memory = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(requirements.size)
                        .memory_type_index(memory_type),
                    None,
                )
                .unwrap();
            device.bind_buffer_memory(buffer, memory, 0).unwrap();
            ImportedBuffer {
                buffer,
                memory,
                device: device.clone(),
            }
        }
    }

    /// Runs the real unpack shader and plane copies on whatever Vulkan device
    /// is present (Mesa lavapipe in CI) and reads both planes back.
    #[test]
    #[ignore = "requires Vulkan; synthetic buffers run with Mesa lavapipe without DMA-BUF import"]
    fn nv15_gpu_unpack_matches_p010_samples() {
        unsafe {
            let entry = ash::Entry::load().unwrap();
            let application = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
            let instance = entry
                .create_instance(
                    &vk::InstanceCreateInfo::default().application_info(&application),
                    None,
                )
                .unwrap();
            let physical = instance.enumerate_physical_devices().unwrap()[0];
            let family = instance
                .get_physical_device_queue_family_properties(physical)
                .iter()
                .position(|family| {
                    family
                        .queue_flags
                        .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
                })
                .unwrap() as u32;
            let priorities = [1.0];
            let queues = [vk::DeviceQueueCreateInfo::default()
                .queue_family_index(family)
                .queue_priorities(&priorities)];
            let device = instance
                .create_device(
                    physical,
                    &vk::DeviceCreateInfo::default().queue_create_infos(&queues),
                    None,
                )
                .unwrap();
            let queue = device.get_device_queue(family, 0);
            let pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(family)
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                    None,
                )
                .unwrap();
            let command = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(pool)
                        .command_buffer_count(1),
                )
                .unwrap()[0];

            // An odd width exercises the padded final group of each row.
            let (width, height, pitch) = (198u32, 66u32, 256usize);
            let mut images =
                Nv15Images::new(&instance, physical, &device, family, width, height).unwrap();
            let staging = images.staging;
            let luma_value =
                |x: u32, y: u32, frame: u32| ((x * 7 + y * 13 + frame * 101) % 1024) as u16;
            let chroma_value =
                |x: u32, y: u32, frame: u32| ((x * 11 + y * 3 + frame * 57 + 500) % 1024) as u16;
            let readback_size = staging.size;
            let readback = host_buffer(
                &instance,
                physical,
                &device,
                readback_size,
                vk::BufferUsageFlags::TRANSFER_DST,
            );
            // Two frames on the same slot: the second must replace the first.
            for frame_index in 0..2 {
                let (metadata, format) = fixture(width, height, pitch);
                let layout = Nv15Layout::new(&metadata, format).unwrap();
                let source = host_buffer(
                    &instance,
                    physical,
                    &device,
                    metadata.objects[0].size as u64,
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                );
                let pointer = device
                    .map_memory(
                        source.memory,
                        0,
                        metadata.objects[0].size as u64,
                        vk::MemoryMapFlags::empty(),
                    )
                    .unwrap()
                    .cast::<u8>();
                let bytes = std::slice::from_raw_parts_mut(pointer, metadata.objects[0].size);
                bytes.fill(0xa5);
                for y in 0..height {
                    let samples = (0..width)
                        .map(|x| luma_value(x, y, frame_index))
                        .collect::<Vec<_>>();
                    let start = y as usize * pitch;
                    pack_nv15_row(&samples, &mut bytes[start..start + pitch]);
                }
                for y in 0..height.div_ceil(2) {
                    let samples = (0..width.div_ceil(2) * 2)
                        .map(|x| chroma_value(x, y, frame_index))
                        .collect::<Vec<_>>();
                    let start = pitch * height as usize + y as usize * pitch;
                    pack_nv15_row(&samples, &mut bytes[start..start + pitch]);
                }
                device.unmap_memory(source.memory);
                let imported = ImportedNv15Frame {
                    buffer: source,
                    layout,
                    source: Arc::new(DecodedVideoFrame {
                        format,
                        planes: Vec::new(),
                        dmabuf: Some(Arc::new(metadata)),
                        vulkan: None,
                        timestamp_us: 0,
                    }),
                };

                device
                    .begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())
                    .unwrap();
                // lavapipe has no foreign queue family, so record with plain
                // ownership: the unpack and copies are what is under test.
                images
                    .record_buffers(&device, command, None, &imported, imported.buffer.buffer)
                    .unwrap();
                let to_source = images
                    .planes
                    .iter()
                    .map(|image| {
                        vk::ImageMemoryBarrier::default()
                            .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .src_access_mask(vk::AccessFlags::SHADER_READ)
                            .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                            .image(image.image)
                            .subresource_range(image_color_range())
                    })
                    .collect::<Vec<_>>();
                device.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &to_source,
                );
                // Read the images (not the staging buffer) back, tightly packed.
                let luma_bytes = u64::from(width * height * 2);
                for (image, offset, (_, plane_width, plane_height)) in [
                    (&images.planes[0], 0, staging.luma),
                    (&images.planes[1], luma_bytes, staging.chroma),
                ] {
                    device.cmd_copy_image_to_buffer(
                        command,
                        image.image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        readback.buffer,
                        &[vk::BufferImageCopy::default()
                            .buffer_offset(offset)
                            .image_subresource(
                                vk::ImageSubresourceLayers::default()
                                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                                    .layer_count(1),
                            )
                            .image_extent(vk::Extent3D {
                                width: plane_width,
                                height: plane_height,
                                depth: 1,
                            })],
                    );
                }
                let back = images
                    .planes
                    .iter()
                    .map(|image| {
                        vk::ImageMemoryBarrier::default()
                            .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                            .dst_access_mask(vk::AccessFlags::SHADER_READ)
                            .image(image.image)
                            .subresource_range(image_color_range())
                    })
                    .collect::<Vec<_>>();
                device.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &back,
                );
                device.end_command_buffer(command).unwrap();
                let commands = [command];
                device
                    .queue_submit(
                        queue,
                        &[vk::SubmitInfo::default().command_buffers(&commands)],
                        vk::Fence::null(),
                    )
                    .unwrap();
                device.queue_wait_idle(queue).unwrap();
                device
                    .reset_command_buffer(command, vk::CommandBufferResetFlags::empty())
                    .unwrap();

                let pointer = device
                    .map_memory(
                        readback.memory,
                        0,
                        readback_size,
                        vk::MemoryMapFlags::empty(),
                    )
                    .unwrap()
                    .cast::<u16>();
                let words = std::slice::from_raw_parts(pointer, readback_size as usize / 2);
                for y in 0..height {
                    for x in 0..width {
                        assert_eq!(
                            words[(y * width + x) as usize],
                            luma_value(x, y, frame_index) << 6,
                            "luma ({x}, {y}) of frame {frame_index}"
                        );
                    }
                }
                let chroma_width = width.div_ceil(2);
                let chroma = &words[(width * height) as usize..];
                for y in 0..height.div_ceil(2) {
                    for x in 0..chroma_width * 2 {
                        assert_eq!(
                            chroma[(y * chroma_width * 2 + x) as usize],
                            chroma_value(x, y, frame_index) << 6,
                            "chroma sample ({x}, {y}) of frame {frame_index}"
                        );
                    }
                }
                device.unmap_memory(readback.memory);
                drop(imported);
            }
            drop(images);
            drop(readback);
            device.destroy_command_pool(pool, None);
            device.destroy_device(None);
            instance.destroy_instance(None);
        }
    }
}
