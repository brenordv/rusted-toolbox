use common_gui_rune::contrast::{Contract, LEVELS, NON_TEXT, appearance_name, over};
use common_gui_rune::{Ds, Surface, selected_secondary_text, selection_fill, surface};

/// The faint dot of "Not connected" stays out: its label says the same in words.
#[test]
fn every_mqtt_contract_pair_meets_its_minimum_in_both_appearances() {
    let ds = Ds::new();
    let mut contract = Contract::default();

    for dark in [true, false] {
        let k = ds.kit(dark);
        let mode = appearance_name(dark);
        let content = surface(k, Surface::Content);
        for level in LEVELS {
            for (name, dot) in [
                ("connected", k.c.success.fg),
                ("waiting", k.c.warning.fg),
                ("failed", k.c.danger.fg),
            ] {
                let pair = format!("{mode} {name} dot on {level:?}");
                contract.check(&pair, dot, surface(k, level), NON_TEXT);
            }
        }

        contract.check(
            &format!("{mode} published check on Content"),
            k.c.success.fg,
            content,
            NON_TEXT,
        );
        contract.check(
            &format!("{mode} retained pin on the selected row"),
            selected_secondary_text(k),
            over(selection_fill(k), content),
            NON_TEXT,
        );
    }

    contract.assert_met();
}
