use tsc_ui::bank::PatchSet;

#[test]
fn fm1_bnk_header_carries_routing_voice_reserve() {
    // Default ROUTING: CH1 FM 2-op x 2 poly (4), CH2 x 4 (4), CH3 x 2 (2), CH4..7 x 1 each.
    let set = PatchSet::default_bank();
    let (bnk, _) = set.to_fm1_bnk_bytes();
    let routing = &bnk[16..32];
    assert_eq!(routing, &[4, 4, 2, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);

    // A channel that no longer fits the 16-voice pool is skipped, as the VST/Web router does.
    let mut big = PatchSet::default_bank();
    big.midi_channels[9].enabled = true;
    big.midi_channels[9].polyphony = 4;
    big.midi_channels[10].enabled = true;
    big.midi_channels[10].polyphony = 1;
    let (bnk, _) = big.to_fm1_bnk_bytes();
    assert_eq!(bnk[16 + 9], 0);
    assert_eq!(bnk[16 + 10], 1);
    assert!(bnk[16..32].iter().map(|&n| n as u32).sum::<u32>() <= 16);
}
