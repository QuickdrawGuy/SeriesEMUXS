use super::*;

impl State {
pub(in crate::Graphics::Commands::Draw) fn find_table_entry(
        &self,
        used: &[UsedResource],
        kind: ResourceType,
        (slot, offset): (u8, u32),
    ) -> Option<(D3D12_RESOURCE_DESC, usize, u8, u64, u32, View)> {
        used.iter().find(|u| {
            u.kind == kind
                && u.root == RootType::Table
                && (u.slot, u.table_offset_dwords) == (slot, offset)
        })?;
        let Some(Root::Table(table)) = self.roots_ref(true).get(usize::from(slot)) else {
            return None;
        };
        let raw_view = crate::Graphics::Descriptor::view(table + u64::from(offset) * 4)?;
        let resolved = crate::Graphics::Descriptor::Host::placed_texture(&raw_view)
            .unwrap_or_else(|| raw_view.clone());
        let resource = match resolved {
            View::Shader(r, _) | View::Unordered(r, ..) => r,
            _ => return None,
        };
        let host = crate::Graphics::Resource::host_resource(resource as This)?;
        // SAFETY: live resource.
        let desc = unsafe { host.GetDesc() };
        Some((desc, resource, slot, *table, offset, raw_view))
    }
}
