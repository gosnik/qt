//! Generated native ABI declarations. See `sdk/native/qt_native_provider_v1.json`.
//
// This file is generated; edit the reviewed JSON contract instead.

use std::ffi::c_void;

pub const ABI_V1: u32 = 1;
pub const OK: i32 = 0;
pub const BAD_ABI: i32 = 1;
pub const INVALID_REQUEST: i32 = 2;
pub const CANCELLED: i32 = 3;
pub const INTERNAL_ERROR: i32 = 4;

#[repr(C)]
pub struct ByteSpan {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
pub struct HostCallV1 {
    pub abi_version: u32,
    pub struct_size: u32,
    pub context: *mut c_void,
    pub write_reply: unsafe extern "C" fn(*mut c_void, ByteSpan) -> i32,
    pub read_blob:
        unsafe extern "C" fn(*mut c_void, ByteSpan, u64, *mut u8, usize, *mut usize) -> i32,
    pub is_cancelled: unsafe extern "C" fn(*mut c_void) -> u8,
    pub log: unsafe extern "C" fn(*mut c_void, u32, ByteSpan) -> i32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct ProviderApiV1 {
    pub abi_version: u32,
    pub struct_size: u32,
    pub create: Option<unsafe extern "C" fn(ByteSpan, *mut *mut c_void) -> i32>,
    pub invoke: Option<unsafe extern "C" fn(*mut c_void, ByteSpan, *const HostCallV1) -> i32>,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}

pub type GetProviderApi = unsafe extern "C" fn(u32, *mut ProviderApiV1, u32) -> i32;
