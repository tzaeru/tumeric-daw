//! VST3 class ids, for the builds that also export VST3 (a plugin crate's `vst3` feature).

/// A plugin's VST3 class id: the 128-bit FNV-1a hash of its CLAP id, so a plugin has one
/// identity to keep stable. Hosts save the class id in their projects: changing a CLAP id, or
/// this function, orphans the plugin in every saved set.
pub const fn class_id(clap_id: &str) -> [u8; 16] {
    const OFFSET_BASIS: u128 = 0x6c62272e07bb014262b821756295c58d;
    const PRIME: u128 = 0x0000000001000000000000000000013b;

    let bytes = clap_id.as_bytes();
    let mut hash = OFFSET_BASIS;
    let mut index = 0;
    while index < bytes.len() {
        hash = (hash ^ bytes[index] as u128).wrapping_mul(PRIME);
        index += 1;
    }
    hash.to_be_bytes()
}

#[cfg(test)]
mod tests {
    use super::class_id;

    /// Pinned: saved host projects hold these ids.
    #[test]
    fn class_ids_never_change() {
        assert_eq!(
            class_id("a"),
            0xd228cb696f1a8caf78912b704e4a8964_u128.to_be_bytes(),
            "the published FNV-1a test vector"
        );
        assert_ne!(
            class_id("tumeric-quest.fx.reverb"),
            class_id("tumeric-quest.fx.vintage-reverb")
        );
    }
}
