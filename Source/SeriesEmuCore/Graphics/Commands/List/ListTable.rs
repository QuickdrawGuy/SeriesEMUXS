use super::*;

pub(in crate::Graphics::Commands::List) const NEWER_METHODS: [(usize, *const ()); 3] = [
    (142, State::quad_mask as *const ()),
    (146, barrier_groups as *const ()),
    (148, allocate_upload as *const ()),
];

pub(in crate::Graphics::Commands::List) const fn list_table(newer: bool) -> [*const (); 160] {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<LIST, 160>());
    let mut i = 0;
    while i < METHODS.len() + MORE_METHODS.len() {
        let (slot, method) = if i < METHODS.len() {
            METHODS[i]
        } else {
            MORE_METHODS[i - METHODS.len()]
        };
        f[if newer { newer_slot(slot) } else { slot }] = method;
        i += 1;
    }
    let mut i = 0;
    while newer && i < NEWER_METHODS.len() {
        f[NEWER_METHODS[i].0] = NEWER_METHODS[i].1;
        i += 1;
    }
    f
}

pub(in crate::Graphics::Commands::List) static LIST_FUNCTIONS: Table<160> = Table(list_table(false));

pub(in crate::Graphics::Commands::List) static NEWER_LIST_FUNCTIONS: Table<160> = Table(list_table(true));
