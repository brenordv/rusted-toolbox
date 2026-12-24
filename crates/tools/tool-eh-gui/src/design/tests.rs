use common_gui_rune::contrast::{Contract, LEVELS, NON_TEXT, appearance_name};
use common_gui_rune::{Ds, Surface, surface};

#[test]
fn every_eh_contract_pair_meets_its_minimum_in_both_appearances() {
    let ds = Ds::new();
    let mut contract = Contract::default();

    for dark in [true, false] {
        let k = ds.kit(dark);
        let mode = appearance_name(dark);
        for level in LEVELS {
            let bg = surface(k, level);
            contract.check(
                &format!("{mode} live dot on {level:?}"),
                k.c.success.fg,
                bg,
                NON_TEXT,
            );
            contract.check(
                &format!("{mode} danger dot on {level:?}"),
                k.c.danger.fg,
                bg,
                NON_TEXT,
            );
        }

        contract.check(
            &format!("{mode} success check on Content"),
            k.c.success.fg,
            surface(k, Surface::Content),
            NON_TEXT,
        );
    }

    contract.assert_met();
}
