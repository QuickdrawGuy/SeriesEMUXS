use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_DESCRIPTOR_HANDLE, ID3D12Resource};


#[inline]
pub(crate) fn wrote(
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
    object: Option<&ID3D12Resource>,
    by: &'static str,
) {
    let _ = (at, object, by);
}

