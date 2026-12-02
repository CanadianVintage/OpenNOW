//! Hardware decoding through Rockchip's MPP library on the vendor (BSP)
//! kernel, where the RK3588 video decoders are driven by `/dev/mpp_service`
//! rather than the mainline V4L2 request API.
//!
//! The library is loaded at run time, so nothing links against it and the
//! decoder simply reports itself unavailable elsewhere. Pictures stay in the
//! decoder's DMA-BUFs: 8-bit streams arrive as linear NV12 and 10-bit ones as
//! linear NV15, the same layouts the V4L2 request path produces, so the
//! presenter imports them the same way.
//!
//! Adapted from the MPP decoder in OpenNOW-4Handhelds (MIT, Zortos).

use std::ffi::{CStr, c_void};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use libloading::Library;

#[path = "mpp_ffi.rs"]
mod ffi;
use ffi::*;

use super::VideoDecoder;
use crate::{
    ChromaLocation, ColorMatrix, ColorPrimaries, ColorRange, ColorTransfer, DecodedVideoFrame,
    DmaBufFrame, DmaBufLayer, DmaBufObject, DmaBufPlane, EncodedVideoFrame, Error, PixelFormat,
    Result, StreamFormat, Subsystem, VideoCodec,
};

const MPP_SERVICE: &str = "/dev/mpp_service";
const DRM_FORMAT_NV12: u32 = u32::from_le_bytes(*b"NV12");
const DRM_FORMAT_NV15: u32 = u32::from_le_bytes(*b"NV15");
const DRM_FORMAT_MOD_LINEAR: u64 = 0;
/// Pictures the decoder may hold at once: a full HEVC reference set plus the
/// few the presenter is still sampling.
const FRAME_POOL_SIZE: i32 = 24;
/// Attempts to queue one access unit while the decoder's input is full.
const SUBMIT_ATTEMPTS: u32 = 64;
const CALLER: &CStr = c"opennow";

type FnCreate = unsafe extern "C" fn(*mut MppCtx, *mut *const MppApi) -> i32;
type FnInit = unsafe extern "C" fn(MppCtx, u32, u32) -> i32;
type FnDestroy = unsafe extern "C" fn(MppCtx) -> i32;
type FnCheckSupportFormat = unsafe extern "C" fn(u32, u32) -> i32;
type FnPacketInit = unsafe extern "C" fn(*mut MppPacket, *const c_void, usize) -> i32;
type FnPacketDeinit = unsafe extern "C" fn(*mut MppPacket) -> i32;
type FnPacketSetPts = unsafe extern "C" fn(MppPacket, i64);
type FnFrameDeinit = unsafe extern "C" fn(*mut MppFrame) -> i32;
type FnFrameU32 = unsafe extern "C" fn(MppFrame) -> u32;
type FnFrameI64 = unsafe extern "C" fn(MppFrame) -> i64;
type FnFrameUsize = unsafe extern "C" fn(MppFrame) -> usize;
type FnFrameBuffer = unsafe extern "C" fn(MppFrame) -> MppBuffer;
type FnBufferFd = unsafe extern "C" fn(MppBuffer, *const libc::c_char) -> i32;
type FnBufferSize = unsafe extern "C" fn(MppBuffer, *const libc::c_char) -> usize;
type FnBufferRef = unsafe extern "C" fn(MppBuffer, *const libc::c_char) -> i32;
type FnGroupGet = unsafe extern "C" fn(
    *mut MppBufferGroup,
    u32,
    u32,
    *const libc::c_char,
    *const libc::c_char,
) -> i32;
type FnGroupLimit = unsafe extern "C" fn(MppBufferGroup, usize, i32) -> i32;
type FnGroup = unsafe extern "C" fn(MppBufferGroup) -> i32;

struct MppLibrary {
    _library: Library,
    create: FnCreate,
    init: FnInit,
    destroy: FnDestroy,
    check_support_format: Option<FnCheckSupportFormat>,
    packet_init: FnPacketInit,
    packet_deinit: FnPacketDeinit,
    packet_set_pts: FnPacketSetPts,
    frame_deinit: FnFrameDeinit,
    frame_width: FnFrameU32,
    frame_height: FnFrameU32,
    frame_hor_stride: FnFrameU32,
    frame_ver_stride: FnFrameU32,
    frame_buf_size: FnFrameUsize,
    frame_errinfo: FnFrameU32,
    frame_discard: FnFrameU32,
    frame_info_change: FnFrameU32,
    frame_eos: FnFrameU32,
    frame_pts: FnFrameI64,
    frame_fmt: FnFrameU32,
    frame_buffer: FnFrameBuffer,
    frame_color_range: Option<FnFrameU32>,
    frame_color_primaries: Option<FnFrameU32>,
    frame_color_trc: Option<FnFrameU32>,
    frame_colorspace: Option<FnFrameU32>,
    frame_chroma_location: Option<FnFrameU32>,
    buffer_fd: FnBufferFd,
    buffer_size: FnBufferSize,
    buffer_inc_ref: FnBufferRef,
    buffer_put: FnBufferRef,
    group_get: FnGroupGet,
    group_limit_config: FnGroupLimit,
    group_clear: FnGroup,
    group_put: FnGroup,
}

impl MppLibrary {
    fn load() -> std::result::Result<Arc<Self>, String> {
        let mut errors = Vec::new();
        for name in [
            "librockchip_mpp.so.1",
            "librockchip_mpp.so.0",
            "librockchip_mpp.so",
        ] {
            // SAFETY: librockchip_mpp has no initialisers that depend on the
            // caller; loading it only maps the library.
            match unsafe { Library::new(name) } {
                Ok(library) => return Self::bind(library).map(Arc::new),
                Err(error) => errors.push(format!("{name}: {error}")),
            }
        }
        Err(format!(
            "Rockchip MPP library not found ({})",
            errors.join("; ")
        ))
    }

    fn bind(library: Library) -> std::result::Result<Self, String> {
        // SAFETY: each symbol is cast to the signature its MPP header declares.
        unsafe {
            macro_rules! required {
                ($name:literal) => {
                    *library
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|error| format!("Rockchip MPP lacks {}: {error}", $name))?
                };
            }
            macro_rules! optional {
                ($name:literal) => {
                    library
                        .get(concat!($name, "\0").as_bytes())
                        .ok()
                        .map(|symbol| *symbol)
                };
            }
            Ok(Self {
                create: required!("mpp_create"),
                init: required!("mpp_init"),
                destroy: required!("mpp_destroy"),
                check_support_format: optional!("mpp_check_support_format"),
                packet_init: required!("mpp_packet_init"),
                packet_deinit: required!("mpp_packet_deinit"),
                packet_set_pts: required!("mpp_packet_set_pts"),
                frame_deinit: required!("mpp_frame_deinit"),
                frame_width: required!("mpp_frame_get_width"),
                frame_height: required!("mpp_frame_get_height"),
                frame_hor_stride: required!("mpp_frame_get_hor_stride"),
                frame_ver_stride: required!("mpp_frame_get_ver_stride"),
                frame_buf_size: required!("mpp_frame_get_buf_size"),
                frame_errinfo: required!("mpp_frame_get_errinfo"),
                frame_discard: required!("mpp_frame_get_discard"),
                frame_info_change: required!("mpp_frame_get_info_change"),
                frame_eos: required!("mpp_frame_get_eos"),
                frame_pts: required!("mpp_frame_get_pts"),
                frame_fmt: required!("mpp_frame_get_fmt"),
                frame_buffer: required!("mpp_frame_get_buffer"),
                frame_color_range: optional!("mpp_frame_get_color_range"),
                frame_color_primaries: optional!("mpp_frame_get_color_primaries"),
                frame_color_trc: optional!("mpp_frame_get_color_trc"),
                frame_colorspace: optional!("mpp_frame_get_colorspace"),
                frame_chroma_location: optional!("mpp_frame_get_chroma_location"),
                buffer_fd: required!("mpp_buffer_get_fd_with_caller"),
                buffer_size: required!("mpp_buffer_get_size_with_caller"),
                buffer_inc_ref: required!("mpp_buffer_inc_ref_with_caller"),
                buffer_put: required!("mpp_buffer_put_with_caller"),
                group_get: required!("mpp_buffer_group_get"),
                group_limit_config: required!("mpp_buffer_group_limit_config"),
                group_clear: required!("mpp_buffer_group_clear"),
                group_put: required!("mpp_buffer_group_put"),
                _library: library,
            })
        }
    }
}

fn library() -> std::result::Result<Arc<MppLibrary>, String> {
    static LIBRARY: OnceLock<std::result::Result<Arc<MppLibrary>, String>> = OnceLock::new();
    LIBRARY.get_or_init(MppLibrary::load).clone()
}

/// Whether this system decodes through MPP: the vendor kernel's MPP service
/// device exists. On mainline kernels it never does, and the V4L2 request
/// decoder is used instead.
pub(crate) fn service_present() -> bool {
    Path::new(MPP_SERVICE).exists()
}

fn coding(codec: VideoCodec) -> Option<u32> {
    match codec {
        VideoCodec::H264 => Some(MPP_VIDEO_CodingAVC),
        VideoCodec::H265 => Some(MPP_VIDEO_CodingHEVC),
        VideoCodec::Av1 => Some(MPP_VIDEO_CodingAV1),
    }
}

/// Returns the decoder description, its largest picture size (unknown, so
/// `None`) and whether 10-bit streams are offered. Only HEVC Main10 is: the
/// decoder writes it as NV15, which the presenter unpacks.
pub(crate) fn probe(
    codec: VideoCodec,
) -> std::result::Result<(String, Option<[u32; 2]>, bool), String> {
    if !service_present() {
        return Err(format!(
            "{MPP_SERVICE} is absent (not a Rockchip vendor kernel)"
        ));
    }
    let library = library()?;
    let coding =
        coding(codec).ok_or_else(|| format!("Rockchip MPP cannot decode {}", codec.label()))?;
    if let Some(check) = library.check_support_format {
        // SAFETY: plain integer arguments.
        let result = unsafe { check(MPP_CTX_DEC, coding) };
        if result != MPP_OK {
            return Err(format!(
                "Rockchip MPP reports no {} decoder ({result})",
                codec.label()
            ));
        }
    }
    let context = Context::open(&library, coding)?;
    drop(context);
    Ok((
        format!("Rockchip MPP {} decoder", codec.label()),
        None,
        codec == VideoCodec::H265,
    ))
}

/// An initialised MPP decoding context, destroyed on drop.
struct Context {
    library: Arc<MppLibrary>,
    ctx: MppCtx,
    api: *const MppApi,
    initialised: bool,
}

impl Context {
    fn open(library: &Arc<MppLibrary>, coding: u32) -> std::result::Result<Self, String> {
        let mut ctx: MppCtx = std::ptr::null_mut();
        let mut api: *const MppApi = std::ptr::null();
        // SAFETY: both out-pointers are valid for writes.
        let created = unsafe { (library.create)(&mut ctx, &mut api) };
        if created != MPP_OK || ctx.is_null() || api.is_null() {
            return Err(format!("mpp_create failed ({created})"));
        }
        let mut context = Self {
            library: Arc::clone(library),
            ctx,
            api,
            initialised: false,
        };
        // Polling never blocks: the session thread drives both queues.
        let mut timeout: i64 = 0;
        for command in [MPP_SET_INPUT_TIMEOUT, MPP_SET_OUTPUT_TIMEOUT] {
            let result = context.control(command, (&mut timeout as *mut i64).cast());
            if result != MPP_OK {
                return Err(format!("MPP timeout setup failed ({result})"));
            }
        }
        // SAFETY: ctx came from mpp_create.
        let initialised = unsafe { (library.init)(ctx, MPP_CTX_DEC, coding) };
        if initialised != MPP_OK {
            return Err(format!("mpp_init failed ({initialised})"));
        }
        context.initialised = true;
        // Output each picture as soon as it is decoded. Streams without
        // reordering already do; this only avoids a startup delay.
        let mut fast_play: u32 = 1;
        let _ = context.control(
            MPP_DEC_SET_ENABLE_FAST_PLAY,
            (&mut fast_play as *mut u32).cast(),
        );
        Ok(context)
    }

    fn control(&self, command: u32, parameter: MppParam) -> i32 {
        // SAFETY: api and ctx came from mpp_create and live as long as self.
        unsafe { ((*self.api).control)(self.ctx, command, parameter) }
    }

    fn api(&self) -> &MppApi {
        // SAFETY: as above.
        unsafe { &*self.api }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: ctx came from mpp_create and is destroyed once; only an
        // initialised context is reset.
        unsafe {
            if self.initialised {
                (self.api().reset)(self.ctx);
            }
            (self.library.destroy)(self.ctx);
        }
    }
}

pub(crate) struct MppDecoder {
    // Declared before the group so the context is destroyed first.
    context: Context,
    group: Option<BufferGroup>,
    codec: VideoCodec,
    format: StreamFormat,
    pending_format_change: Option<StreamFormat>,
}

// SAFETY: the MPP context is only used from the thread that owns the decoder.
unsafe impl Send for MppDecoder {}

impl MppDecoder {
    pub(crate) fn open(codec: VideoCodec, format: StreamFormat) -> Result<Self> {
        if !service_present() {
            return Err(Error::unavailable(
                Subsystem::V4l2,
                format!("{MPP_SERVICE} is absent"),
            ));
        }
        if format.pixel_format.is_ten_bit() && codec != VideoCodec::H265 {
            return Err(Error::unavailable(
                Subsystem::V4l2,
                format!(
                    "Rockchip MPP presents 10-bit only for H.265, not {}",
                    codec.label()
                ),
            ));
        }
        let library = library().map_err(|error| Error::unavailable(Subsystem::V4l2, error))?;
        let coding = coding(codec).ok_or_else(|| {
            Error::unavailable(
                Subsystem::V4l2,
                format!("Rockchip MPP cannot decode {}", codec.label()),
            )
        })?;
        let context = Context::open(&library, coding)
            .map_err(|error| Error::unavailable(Subsystem::V4l2, error))?;
        Ok(Self {
            context,
            group: None,
            codec,
            format,
            pending_format_change: None,
        })
    }

    fn library(&self) -> &MppLibrary {
        &self.context.library
    }

    /// Queues one access unit. Returns false while the decoder's input is full.
    fn submit(&mut self, data: &[u8], pts: i64) -> Result<bool> {
        let library = Arc::clone(&self.context.library);
        let mut packet: MppPacket = std::ptr::null_mut();
        // SAFETY: MPP copies nothing here; the packet borrows `data`, which
        // outlives the decode_put_packet call below.
        let initialised =
            unsafe { (library.packet_init)(&mut packet, data.as_ptr().cast(), data.len()) };
        if initialised != MPP_OK || packet.is_null() {
            return Err(Error::backend(
                Subsystem::V4l2,
                format!("mpp_packet_init failed ({initialised})"),
            ));
        }
        // SAFETY: packet is valid until deinit; the decoder copies its bytes.
        let queued = unsafe {
            (library.packet_set_pts)(packet, pts);
            let queued = (self.context.api().decode_put_packet)(self.context.ctx, packet);
            (library.packet_deinit)(&mut packet);
            queued
        };
        match queued {
            MPP_OK => Ok(true),
            MPP_NOK | MPP_ERR_TIMEOUT | MPP_ERR_BUFFER_FULL => Ok(false),
            error => Err(Error::backend(
                Subsystem::V4l2,
                format!("mpp decode_put_packet failed ({error})"),
            )),
        }
    }

    /// Takes every picture the decoder has finished.
    fn drain(&mut self, output: &mut Vec<DecodedVideoFrame>) -> Result<()> {
        loop {
            let mut frame: MppFrame = std::ptr::null_mut();
            // SAFETY: the out-pointer is valid; a returned frame is released
            // with mpp_frame_deinit below.
            let result =
                unsafe { (self.context.api().decode_get_frame)(self.context.ctx, &mut frame) };
            if frame.is_null() {
                return match result {
                    MPP_OK | MPP_NOK | MPP_ERR_TIMEOUT => Ok(()),
                    error => Err(Error::backend(
                        Subsystem::V4l2,
                        format!("mpp decode_get_frame failed ({error})"),
                    )),
                };
            }
            let handled = self.handle_frame(frame);
            // SAFETY: frame came from decode_get_frame; buffers it references
            // that were exported hold their own reference.
            unsafe { (self.library().frame_deinit)(&mut frame) };
            if let Some(picture) = handled? {
                output.push(picture);
            }
        }
    }

    fn handle_frame(&mut self, frame: MppFrame) -> Result<Option<DecodedVideoFrame>> {
        let library = Arc::clone(&self.context.library);
        // SAFETY: frame is a live MppFrame for the duration of this call.
        let (info_change, eos, discard, errinfo, buffer) = unsafe {
            (
                (library.frame_info_change)(frame),
                (library.frame_eos)(frame),
                (library.frame_discard)(frame),
                (library.frame_errinfo)(frame),
                (library.frame_buffer)(frame),
            )
        };
        if info_change != 0 {
            self.accept_info_change(frame)?;
            return Ok(None);
        }
        if buffer.is_null() {
            // An end-of-stream marker carries no picture.
            return if eos != 0 {
                Ok(None)
            } else {
                Err(Error::backend(
                    Subsystem::V4l2,
                    "MPP returned a picture without a buffer",
                ))
            };
        }
        if discard != 0 || errinfo != 0 {
            return Err(Error::ReferenceLost {
                subsystem: Subsystem::V4l2,
                reason: format!(
                    "MPP flagged a damaged picture (discard {discard}, error {errinfo:#x})"
                ),
            });
        }
        // SAFETY: as above.
        let picture = unsafe {
            Picture {
                width: (library.frame_width)(frame),
                height: (library.frame_height)(frame),
                hor_stride: (library.frame_hor_stride)(frame),
                ver_stride: (library.frame_ver_stride)(frame),
                mpp_format: (library.frame_fmt)(frame),
                buffer_size: (library.buffer_size)(buffer, CALLER.as_ptr()),
                pts: (library.frame_pts)(frame),
            }
        };
        let colors = frame_colors(&library, frame);
        let layout = picture.layout(self.codec)?;
        let format = StreamFormat {
            width: picture.width,
            height: picture.height,
            pixel_format: layout.pixel_format,
            ..colors.apply(self.format)
        };
        let dmabuf = export(library, buffer, &layout)?;
        Ok(Some(DecodedVideoFrame {
            format,
            planes: Vec::new(),
            dmabuf: Some(Arc::new(dmabuf)),
            vulkan: None,
            timestamp_us: u64::try_from(picture.pts).unwrap_or(0),
        }))
    }

    /// The decoder found the stream's size: give it a picture pool and let it
    /// continue.
    fn accept_info_change(&mut self, frame: MppFrame) -> Result<()> {
        let library = Arc::clone(&self.context.library);
        // SAFETY: frame is live for this call.
        let (width, height, buffer_size) = unsafe {
            (
                (library.frame_width)(frame),
                (library.frame_height)(frame),
                (library.frame_buf_size)(frame),
            )
        };
        if width == 0 || height == 0 || buffer_size == 0 {
            return Err(Error::backend(
                Subsystem::V4l2,
                "MPP reported a stream change without a picture size",
            ));
        }
        let group = match self.group.take() {
            Some(group) => {
                group.clear()?;
                group
            }
            None => BufferGroup::new(Arc::clone(&library))?,
        };
        // SAFETY: the group handle is live; MPP keeps its own reference.
        let limited =
            unsafe { (library.group_limit_config)(group.handle, buffer_size, FRAME_POOL_SIZE) };
        let attached = self
            .context
            .control(MPP_DEC_SET_EXT_BUF_GROUP, group.handle);
        self.group = Some(group);
        if limited != MPP_OK || attached != MPP_OK {
            return Err(Error::backend(
                Subsystem::V4l2,
                format!("MPP picture pool setup failed ({limited}, {attached})"),
            ));
        }
        let ready = self
            .context
            .control(MPP_DEC_SET_INFO_CHANGE_READY, std::ptr::null_mut());
        if ready != MPP_OK {
            return Err(Error::backend(
                Subsystem::V4l2,
                format!("MPP stream change acknowledgement failed ({ready})"),
            ));
        }
        if width != self.format.width || height != self.format.height {
            self.format.width = width;
            self.format.height = height;
            self.pending_format_change = Some(self.format);
        }
        Ok(())
    }
}

impl VideoDecoder for MppDecoder {
    fn decode(&mut self, frame: &EncodedVideoFrame) -> Result<Vec<DecodedVideoFrame>> {
        let mut output = Vec::new();
        let pts = i64::try_from(frame.timestamp_us).unwrap_or(i64::MAX);
        for attempt in 0..SUBMIT_ATTEMPTS {
            self.drain(&mut output)?;
            if self.submit(frame.data.as_ref(), pts)? {
                self.drain(&mut output)?;
                return Ok(output);
            }
            // Pictures still held by the presenter keep the pool full; give
            // the decoder a moment to finish one before trying again.
            if attempt + 1 < SUBMIT_ATTEMPTS {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        Err(Error::ReferenceLost {
            subsystem: Subsystem::V4l2,
            reason: "Rockchip MPP did not accept the picture; its input stayed full".to_owned(),
        })
    }

    fn poll(&mut self) -> Result<Vec<DecodedVideoFrame>> {
        let mut output = Vec::new();
        self.drain(&mut output)?;
        Ok(output)
    }

    fn flush(&mut self) -> Result<Vec<DecodedVideoFrame>> {
        let mut output = Vec::new();
        self.drain(&mut output)?;
        // SAFETY: ctx is live.
        unsafe { (self.context.api().reset)(self.context.ctx) };
        Ok(output)
    }

    fn take_format_change(&mut self) -> Option<StreamFormat> {
        self.pending_format_change.take()
    }
}

struct BufferGroup {
    library: Arc<MppLibrary>,
    handle: MppBufferGroup,
}

impl BufferGroup {
    /// DMA heaps are MPP's preferred allocator; older BSP kernels only offer
    /// the DRM or ION ones.
    fn new(library: Arc<MppLibrary>) -> Result<Self> {
        let mut last = MPP_NOK;
        for kind in [
            MPP_BUFFER_TYPE_DMA_HEAP,
            MPP_BUFFER_TYPE_DRM,
            MPP_BUFFER_TYPE_ION,
        ] {
            let mut handle: MppBufferGroup = std::ptr::null_mut();
            // SAFETY: the out-pointer is valid; tag and caller are C strings.
            last = unsafe {
                (library.group_get)(
                    &mut handle,
                    kind,
                    MPP_BUFFER_INTERNAL,
                    CALLER.as_ptr(),
                    CALLER.as_ptr(),
                )
            };
            if last == MPP_OK && !handle.is_null() {
                return Ok(Self { library, handle });
            }
        }
        Err(Error::backend(
            Subsystem::V4l2,
            format!("MPP picture pool creation failed ({last})"),
        ))
    }

    fn clear(&self) -> Result<()> {
        // SAFETY: handle is live.
        let result = unsafe { (self.library.group_clear)(self.handle) };
        if result == MPP_OK {
            Ok(())
        } else {
            Err(Error::backend(
                Subsystem::V4l2,
                format!("MPP picture pool reset failed ({result})"),
            ))
        }
    }
}

impl Drop for BufferGroup {
    fn drop(&mut self) {
        // SAFETY: handle came from mpp_buffer_group_get. Buffers still held
        // by the presenter keep the group's memory until they are put.
        unsafe { (self.library.group_put)(self.handle) };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Picture {
    width: u32,
    height: u32,
    /// Bytes per row, for NV15 too.
    hor_stride: u32,
    /// Rows the luma plane occupies before the chroma plane starts.
    ver_stride: u32,
    mpp_format: u32,
    buffer_size: usize,
    pts: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    fourcc: u32,
    pixel_format: PixelFormat,
    pitch: usize,
    chroma_offset: usize,
    size: usize,
}

impl Picture {
    /// Describes the picture as a linear NV12 or NV15 DMA-BUF, or refuses
    /// layouts the presenter cannot read.
    fn layout(&self, codec: VideoCodec) -> Result<Layout> {
        let unsupported = |reason: String| Error::unavailable(Subsystem::V4l2, reason);
        if self.mpp_format & (MPP_FRAME_FBC_MASK | MPP_FRAME_TILE_FLAG) != 0 {
            return Err(unsupported(format!(
                "MPP returned a compressed or tiled picture (format {:#x})",
                self.mpp_format
            )));
        }
        let (fourcc, pixel_format, bits) = match self.mpp_format & MPP_FRAME_FMT_MASK {
            MPP_FMT_YUV420SP => (DRM_FORMAT_NV12, PixelFormat::Nv12, 8),
            MPP_FMT_YUV420SP_10BIT if codec == VideoCodec::H265 => {
                (DRM_FORMAT_NV15, PixelFormat::P010, 10)
            }
            other => {
                return Err(unsupported(format!(
                    "MPP returned picture format {other:#x} for {}; only NV12, and NV15 for H.265, are presented",
                    codec.label()
                )));
            }
        };
        let width = self.width as usize;
        let height = self.height as usize;
        let pitch = self.hor_stride as usize;
        let rows = self.ver_stride as usize;
        let row_bytes = (width * bits).div_ceil(8);
        if width < 2 || height < 2 || height % 2 != 0 || pitch < row_bytes || rows < height {
            return Err(unsupported(format!(
                "MPP returned an unusable {}x{} picture with stride {}x{}",
                self.width, self.height, self.hor_stride, self.ver_stride
            )));
        }
        let invalid = || Error::backend(Subsystem::V4l2, "MPP picture size overflows");
        let chroma_offset = pitch.checked_mul(rows).ok_or_else(invalid)?;
        let needed = chroma_offset
            .checked_add(pitch.checked_mul(height / 2).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        if self.buffer_size != 0 && self.buffer_size < needed {
            return Err(Error::backend(
                Subsystem::V4l2,
                format!(
                    "MPP buffer holds {} bytes but the picture needs {needed}",
                    self.buffer_size
                ),
            ));
        }
        Ok(Layout {
            fourcc,
            pixel_format,
            pitch,
            chroma_offset,
            size: self.buffer_size.max(needed),
        })
    }
}

/// Keeps an MPP picture buffer out of the decoder's pool until the presenter
/// has finished sampling it.
struct HeldBuffer {
    library: Arc<MppLibrary>,
    buffer: usize,
    fd: i32,
}

// SAFETY: MPP buffer references are reference counted inside the library and
// may be released from any thread.
unsafe impl Send for HeldBuffer {}
unsafe impl Sync for HeldBuffer {}

impl Drop for HeldBuffer {
    fn drop(&mut self) {
        // SAFETY: fd is our duplicate, and the buffer holds the reference
        // taken in export().
        unsafe {
            libc::close(self.fd);
            (self.library.buffer_put)(self.buffer as MppBuffer, CALLER.as_ptr());
        }
    }
}

fn export(library: Arc<MppLibrary>, buffer: MppBuffer, layout: &Layout) -> Result<DmaBufFrame> {
    // SAFETY: buffer is live while its frame is; the descriptor is duplicated
    // so the presenter's copy survives the buffer returning to the pool.
    let fd = unsafe { libc::dup((library.buffer_fd)(buffer, CALLER.as_ptr())) };
    if fd < 0 {
        return Err(Error::backend(
            Subsystem::V4l2,
            "MPP picture buffer has no DMA-BUF descriptor",
        ));
    }
    // SAFETY: as above; the matching put happens in HeldBuffer::drop.
    if unsafe { (library.buffer_inc_ref)(buffer, CALLER.as_ptr()) } != MPP_OK {
        // SAFETY: fd is our duplicate.
        unsafe { libc::close(fd) };
        return Err(Error::backend(
            Subsystem::V4l2,
            "MPP picture buffer could not be retained",
        ));
    }
    let owner = HeldBuffer {
        library,
        buffer: buffer as usize,
        fd,
    };
    Ok(DmaBufFrame::new(
        vec![DmaBufObject {
            fd,
            size: layout.size,
            format_modifier: DRM_FORMAT_MOD_LINEAR,
        }],
        vec![DmaBufLayer {
            format: layout.fourcc,
            planes: vec![
                DmaBufPlane {
                    object_index: 0,
                    offset: 0,
                    pitch: layout.pitch,
                },
                DmaBufPlane {
                    object_index: 0,
                    offset: layout.chroma_offset,
                    pitch: layout.pitch,
                },
            ],
        }],
        Arc::new(owner),
    ))
}

/// The colour description MPP parsed from the stream, in H.273 code points.
/// Zero (or 2, "unspecified", for primaries and transfer) leaves the
/// session's negotiated value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct FrameColors {
    range: u32,
    primaries: u32,
    transfer: u32,
    matrix: u32,
    chroma_location: u32,
}

fn frame_colors(library: &MppLibrary, frame: MppFrame) -> FrameColors {
    // SAFETY: frame is live; every getter only reads it.
    let read = |getter: Option<FnFrameU32>| getter.map_or(0, |get| unsafe { get(frame) });
    FrameColors {
        range: read(library.frame_color_range),
        primaries: read(library.frame_color_primaries),
        transfer: read(library.frame_color_trc),
        matrix: read(library.frame_colorspace),
        chroma_location: read(library.frame_chroma_location),
    }
}

impl FrameColors {
    fn apply(self, defaults: StreamFormat) -> StreamFormat {
        StreamFormat {
            color_range: match self.range {
                1 => ColorRange::Limited,
                MPP_FRAME_RANGE_JPEG => ColorRange::Full,
                _ => defaults.color_range,
            },
            color_primaries: match self.primaries {
                1 => ColorPrimaries::Bt709,
                MPP_FRAME_PRI_BT2020 => ColorPrimaries::Bt2020,
                _ => defaults.color_primaries,
            },
            color_transfer: match self.transfer {
                MPP_FRAME_TRC_SMPTEST2084 => ColorTransfer::Pq,
                MPP_FRAME_TRC_ARIB_STD_B67 => ColorTransfer::Hlg,
                // BT.709, SMPTE 170M, sRGB and the BT.2020 SDR curves.
                1 | 6 | 13 | 14 | 15 => ColorTransfer::Sdr,
                _ => defaults.color_transfer,
            },
            color_matrix: match self.matrix {
                MPP_FRAME_SPC_BT709 => ColorMatrix::Bt709,
                MPP_FRAME_SPC_BT470BG | MPP_FRAME_SPC_SMPTE170M => ColorMatrix::Bt601,
                MPP_FRAME_SPC_BT2020_NCL => ColorMatrix::Bt2020,
                _ => defaults.color_matrix,
            },
            chroma_location: match self.chroma_location {
                MPP_CHROMA_LOC_LEFT => ChromaLocation::Left,
                MPP_CHROMA_LOC_CENTER => ChromaLocation::Center,
                MPP_CHROMA_LOC_TOPLEFT => ChromaLocation::TopLeft,
                _ => defaults.chroma_location,
            },
            ..defaults
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sdr() -> StreamFormat {
        StreamFormat {
            width: 3840,
            height: 2160,
            pixel_format: PixelFormat::Nv12,
            color_range: ColorRange::Limited,
            color_matrix: ColorMatrix::Bt709,
            color_transfer: ColorTransfer::Sdr,
            color_primaries: ColorPrimaries::Bt709,
            chroma_location: ChromaLocation::Left,
        }
    }

    fn picture(mpp_format: u32, hor_stride: u32) -> Picture {
        Picture {
            width: 3840,
            height: 2160,
            hor_stride,
            ver_stride: 2176,
            mpp_format,
            buffer_size: 0,
            pts: 0,
        }
    }

    #[test]
    fn codec_ids_match_rk_type_h() {
        assert_eq!(coding(VideoCodec::H264), Some(7));
        assert_eq!(coding(VideoCodec::H265), Some(0x0100_0004));
        assert_eq!(coding(VideoCodec::Av1), Some(0x0100_0008));
    }

    #[test]
    fn eight_bit_pictures_are_linear_nv12_with_padded_rows() {
        let layout = picture(MPP_FMT_YUV420SP, 3840)
            .layout(VideoCodec::H265)
            .unwrap();
        assert_eq!(layout.fourcc, DRM_FORMAT_NV12);
        assert_eq!(layout.pixel_format, PixelFormat::Nv12);
        assert_eq!(layout.pitch, 3840);
        assert_eq!(layout.chroma_offset, 3840 * 2176);
        assert_eq!(layout.size, 3840 * 2176 + 3840 * 1080);
    }

    #[test]
    fn ten_bit_hevc_pictures_are_nv15_with_byte_strides() {
        // 3840 10-bit samples are 4800 bytes per row.
        let layout = picture(MPP_FMT_YUV420SP_10BIT, 4864)
            .layout(VideoCodec::H265)
            .unwrap();
        assert_eq!(layout.fourcc, DRM_FORMAT_NV15);
        assert_eq!(layout.pixel_format, PixelFormat::P010);
        assert_eq!(layout.pitch, 4864);
        assert_eq!(layout.chroma_offset, 4864 * 2176);
        assert!(
            picture(MPP_FMT_YUV420SP_10BIT, 4799)
                .layout(VideoCodec::H265)
                .is_err()
        );
    }

    #[test]
    fn unsupported_layouts_are_refused() {
        // 10-bit is only presented for H.265.
        assert!(
            picture(MPP_FMT_YUV420SP_10BIT, 4864)
                .layout(VideoCodec::Av1)
                .is_err()
        );
        // AFBC-compressed and tiled output.
        assert!(
            picture(MPP_FMT_YUV420SP | 0x0010_0000, 3840)
                .layout(VideoCodec::H265)
                .is_err()
        );
        assert!(
            picture(MPP_FMT_YUV420SP | MPP_FRAME_TILE_FLAG, 3840)
                .layout(VideoCodec::H264)
                .is_err()
        );
        // 4:2:2.
        assert!(picture(2, 3840).layout(VideoCodec::H264).is_err());
        // A buffer too small for the picture.
        let small = Picture {
            buffer_size: 3840 * 2160,
            ..picture(MPP_FMT_YUV420SP, 3840)
        };
        assert!(small.layout(VideoCodec::H264).is_err());
    }

    #[test]
    fn stream_colors_override_only_what_the_stream_states() {
        let hdr = FrameColors {
            range: 1,
            primaries: MPP_FRAME_PRI_BT2020,
            transfer: MPP_FRAME_TRC_SMPTEST2084,
            matrix: MPP_FRAME_SPC_BT2020_NCL,
            chroma_location: MPP_CHROMA_LOC_TOPLEFT,
        }
        .apply(sdr());
        assert_eq!(hdr.color_primaries, ColorPrimaries::Bt2020);
        assert_eq!(hdr.color_transfer, ColorTransfer::Pq);
        assert_eq!(hdr.color_matrix, ColorMatrix::Bt2020);
        assert_eq!(hdr.chroma_location, ChromaLocation::TopLeft);
        assert_eq!(hdr.width, 3840);

        assert_eq!(FrameColors::default().apply(sdr()), sdr());
        // "Unspecified" primaries and transfer (2) keep the negotiated values.
        let unspecified = FrameColors {
            primaries: 2,
            transfer: 2,
            range: MPP_FRAME_RANGE_JPEG,
            ..FrameColors::default()
        }
        .apply(sdr());
        assert_eq!(unspecified.color_primaries, ColorPrimaries::Bt709);
        assert_eq!(unspecified.color_range, ColorRange::Full);
    }

    /// Needs librockchip_mpp on the library path; built from
    /// rockchip-linux/mpp it also runs on x86, without decoder hardware.
    #[test]
    #[ignore = "needs librockchip_mpp"]
    fn real_library_binds_and_knows_every_codec_id() {
        let library = library().expect("librockchip_mpp loads and binds");
        let check = library
            .check_support_format
            .expect("mpp_check_support_format is exported");
        for codec in [VideoCodec::H264, VideoCodec::H265, VideoCodec::Av1] {
            let id = coding(codec).unwrap();
            // SAFETY: plain integer arguments.
            assert_eq!(
                unsafe { check(MPP_CTX_DEC, id) },
                MPP_OK,
                "{}",
                codec.label()
            );
        }
        // SAFETY: as above. An unknown id is refused, so the check is real.
        assert_ne!(unsafe { check(MPP_CTX_DEC, 0x7f00_0001) }, MPP_OK);
        // The timeout commands are handled by the context itself, so they
        // succeed even without decoder hardware; a wrong command id would
        // fail there instead of at mpp_init.
        match Context::open(&library, MPP_VIDEO_CodingHEVC) {
            Ok(_) => {}
            Err(error) => assert!(error.starts_with("mpp_init"), "{error}"),
        }
    }

    #[test]
    fn probe_reports_absence_without_the_vendor_service() {
        if service_present() {
            return;
        }
        assert!(probe(VideoCodec::H265).unwrap_err().contains(MPP_SERVICE));
        assert!(MppDecoder::open(VideoCodec::H265, sdr()).is_err());
    }
}
