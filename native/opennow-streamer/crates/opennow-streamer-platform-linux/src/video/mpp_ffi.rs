//! The parts of Rockchip's MPP C API (`librockchip_mpp`) the MPP decoder uses.
//! Values come from the rockchip-linux/mpp headers `rk_type.h`,
//! `rk_mpi_cmd.h`, `rk_mpi.h`, `mpp_err.h`, `mpp_frame.h` and `mpp_buffer.h`.
#![allow(non_upper_case_globals, dead_code)]

use std::ffi::c_void;

pub(super) const MPP_OK: i32 = 0;
pub(super) const MPP_NOK: i32 = -1;
pub(super) const MPP_ERR_TIMEOUT: i32 = -8;
pub(super) const MPP_ERR_BUFFER_FULL: i32 = -1012;

// MppCtxType
pub(super) const MPP_CTX_DEC: u32 = 0;

// MppCodingType. HEVC and AV1 sit in the extended range after VC1.
pub(super) const MPP_VIDEO_CodingAVC: u32 = 7;
pub(super) const MPP_VIDEO_CodingHEVC: u32 = 0x0100_0004;
pub(super) const MPP_VIDEO_CodingAV1: u32 = 0x0100_0008;

// MpiCmd: the module and context ids live in the high bits.
pub(super) const MPP_SET_INPUT_TIMEOUT: u32 = 0x0020_0006;
pub(super) const MPP_SET_OUTPUT_TIMEOUT: u32 = 0x0020_0007;
const MPP_DEC_CMD_BASE: u32 = 0x0031_0000;
pub(super) const MPP_DEC_SET_EXT_BUF_GROUP: u32 = MPP_DEC_CMD_BASE + 2;
pub(super) const MPP_DEC_SET_INFO_CHANGE_READY: u32 = MPP_DEC_CMD_BASE + 3;
pub(super) const MPP_DEC_SET_ENABLE_FAST_PLAY: u32 = MPP_DEC_CMD_BASE + 14;

// MppBufferMode and MppBufferType
pub(super) const MPP_BUFFER_INTERNAL: u32 = 0;
pub(super) const MPP_BUFFER_TYPE_ION: u32 = 1;
pub(super) const MPP_BUFFER_TYPE_DRM: u32 = 3;
pub(super) const MPP_BUFFER_TYPE_DMA_HEAP: u32 = 4;

// MppFrameFormat
pub(super) const MPP_FRAME_FMT_MASK: u32 = 0x000f_ffff;
pub(super) const MPP_FRAME_FBC_MASK: u32 = 0x00f0_0000;
pub(super) const MPP_FRAME_TILE_FLAG: u32 = 0x0200_0000;
/// NV12.
pub(super) const MPP_FMT_YUV420SP: u32 = 0;
/// Packed 10-bit 4:2:0, the layout DRM calls NV15.
pub(super) const MPP_FMT_YUV420SP_10BIT: u32 = 1;

// MppFrame colour enums follow ITU-T H.273, like FFmpeg's.
pub(super) const MPP_FRAME_RANGE_JPEG: u32 = 2;
pub(super) const MPP_FRAME_PRI_BT2020: u32 = 9;
pub(super) const MPP_FRAME_TRC_SMPTEST2084: u32 = 16;
pub(super) const MPP_FRAME_TRC_ARIB_STD_B67: u32 = 18;
pub(super) const MPP_FRAME_SPC_BT709: u32 = 1;
pub(super) const MPP_FRAME_SPC_BT470BG: u32 = 5;
pub(super) const MPP_FRAME_SPC_SMPTE170M: u32 = 6;
pub(super) const MPP_FRAME_SPC_BT2020_NCL: u32 = 9;
pub(super) const MPP_CHROMA_LOC_LEFT: u32 = 1;
pub(super) const MPP_CHROMA_LOC_CENTER: u32 = 2;
pub(super) const MPP_CHROMA_LOC_TOPLEFT: u32 = 3;

pub(super) type MppCtx = *mut c_void;
pub(super) type MppPacket = *mut c_void;
pub(super) type MppFrame = *mut c_void;
pub(super) type MppBuffer = *mut c_void;
pub(super) type MppBufferGroup = *mut c_void;
pub(super) type MppParam = *mut c_void;

/// `MppApi` from `rk_mpi.h`. Only the leading members are declared; the
/// library owns the struct and this side only reads through a pointer.
#[repr(C)]
pub(super) struct MppApi {
    pub size: u32,
    pub version: u32,
    pub decode: unsafe extern "C" fn(MppCtx, MppPacket, *mut MppFrame) -> i32,
    pub decode_put_packet: unsafe extern "C" fn(MppCtx, MppPacket) -> i32,
    pub decode_get_frame: unsafe extern "C" fn(MppCtx, *mut MppFrame) -> i32,
    pub encode: unsafe extern "C" fn(MppCtx, MppFrame, *mut MppPacket) -> i32,
    pub encode_put_frame: unsafe extern "C" fn(MppCtx, MppFrame) -> i32,
    pub encode_get_packet: unsafe extern "C" fn(MppCtx, *mut MppPacket) -> i32,
    pub isp: unsafe extern "C" fn(MppCtx, MppFrame, MppFrame) -> i32,
    pub isp_put_frame: unsafe extern "C" fn(MppCtx, MppFrame) -> i32,
    pub isp_get_frame: unsafe extern "C" fn(MppCtx, *mut MppFrame) -> i32,
    pub poll: unsafe extern "C" fn(MppCtx, u32, u32) -> i32,
    pub dequeue: unsafe extern "C" fn(MppCtx, u32, *mut *mut c_void) -> i32,
    pub enqueue: unsafe extern "C" fn(MppCtx, u32, *mut c_void) -> i32,
    pub reset: unsafe extern "C" fn(MppCtx) -> i32,
    pub control: unsafe extern "C" fn(MppCtx, u32, MppParam) -> i32,
}
