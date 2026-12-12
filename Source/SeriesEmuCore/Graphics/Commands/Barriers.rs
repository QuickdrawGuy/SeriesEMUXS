use windows::Win32::Graphics::Direct3D12::{
    D3D12_BARRIER_GROUP, D3D12_BARRIER_GROUP_0, D3D12_BARRIER_TYPE_GLOBAL,
    D3D12_BARRIER_TYPE_TEXTURE, D3D12_GLOBAL_BARRIER, D3D12_TEXTURE_BARRIER,
    ID3D12GraphicsCommandList, ID3D12GraphicsCommandList7, ID3D12Resource,
};
use windows::core::Interface;

use crate::Graphics::Host::HostList;

#[cfg(test)]
mod Tests;

mod ReadOps;
pub(crate) use self::ReadOps::*;
mod ReadMethods;
pub(crate) use self::ReadMethods::*;
