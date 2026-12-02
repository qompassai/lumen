//! Standing integration tests for lumen-loadout, including the
//! lane's positive controls: illegal kits (conflicting pair,
//! over-slot, duplicate, unmet requirement, unowned item) MUST
//! be refused, and a kit made illegal by an unequip MUST fail
//! whole-kit validation.

use std::collections::BTreeSet;

use lumen_loadout::{Ability, Catalog, Collection, Loadout, Powerup, TraversalGate};

fn tags(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

/// A small synthetic catalog: two boss abilities, one powerup,
/// one conflict pair, one requirement. No game content; the
/// tables are the mechanism's data surface.
fn catalog() -> Catalog {
    let mut c = Catalog::default();
    c.add_ability(Ability {
        id: "dash".to_string(),
        source_boss: "boss-a".to_string(),
        tags: tags(&["move", "air"]),
    });
    c.add_ability(Ability {
        id: "shell".to_string(),
        source_boss: "boss-b".to_string(),
        tags: tags(&["guard", "heavy"]),
    });
    c.add_ability(Ability {
        id: "phase".to_string(),
        source_boss: "boss-c".to_string(),
        tags: tags(&["move", "phase"]),
    });
    c.add_powerup(Powerup {
        id: "cell".to_string(),
        tags: tags(&["energy"]),
    });
    c.add_powerup(Powerup {
        id: "amplifier".to_string(),
        tags: tags(&["boost"]),
    });
    // dash and phase are alternative movement kits: never both.
    c.add_conflict("dash", "phase");
    // The amplifier only works on top of a powered kit.
    c.add_requirement("amplifier", "cell");
    c
}

fn collection(catalog: &Catalog) -> Collection {
    let mut col = Collection::default();
    assert!(col.defeat_boss(catalog, "boss-a"));
    assert!(col.defeat_boss(catalog, "boss-b"));
    assert!(col.defeat_boss(catalog, "boss-c"));
    assert!(col.add_powerup(catalog, "cell"));
    assert!(col.add_powerup(catalog, "amplifier"));
    col
}

#[test]
fn defeated_boss_yields_ability_unknown_boss_yields_nothing() {
    let c = catalog();
    let mut col = Collection::default();
    assert!(col.defeat_boss(&c, "boss-a"));
    assert!(col.owns("dash"));
    // Positive control: an unknown boss yields nothing.
    assert!(!col.defeat_boss(&c, "boss-zzz"));
    assert!(!col.owns("shell"));
    // Positive control: an undefined powerup cannot be picked up.
    assert!(!col.add_powerup(&c, "nope"));
}

#[test]
fn kit_is_tag_union_and_gates_check_the_kit() {
    let c = catalog();
    let col = collection(&c);
    let mut kit = Loadout::new(3);
    kit.equip(&c, &col, "dash").expect("dash equips");
    kit.equip(&c, &col, "shell").expect("shell equips");
    assert_eq!(kit.kit_tags(&c), tags(&["move", "air", "guard", "heavy"]));
    let gate = TraversalGate {
        id: "sky-bridge".to_string(),
        required: tags(&["move", "guard"]),
    };
    assert!(gate.passes(&kit, &c));
    // A gate asking for a tag nobody brought stays shut.
    let hard = TraversalGate {
        id: "phase-door".to_string(),
        required: tags(&["phase"]),
    };
    assert!(!hard.passes(&kit, &c));
}

#[test]
fn powerup_combines_into_the_kit() {
    let c = catalog();
    let col = collection(&c);
    let mut kit = Loadout::new(3);
    kit.equip(&c, &col, "dash").expect("dash equips");
    assert!(!kit.passes_gate(&c, &tags(&["move", "energy"])));
    kit.equip(&c, &col, "cell").expect("cell equips");
    assert!(kit.passes_gate(&c, &tags(&["move", "energy"])));
}

#[test]
fn positive_control_illegal_kits_are_refused() {
    let c = catalog();
    let col = collection(&c);

    // Conflict: dash and phase may not coexist.
    let mut kit = Loadout::new(4);
    kit.equip(&c, &col, "dash").expect("dash equips");
    let err = kit.equip(&c, &col, "phase").expect_err("conflict refused");
    assert_eq!(err.code(), "conflict");
    assert_eq!(kit.equipped, vec!["dash".to_string()]);

    // Requirement: the amplifier needs the cell equipped first.
    let mut kit2 = Loadout::new(4);
    let err = kit2
        .equip(&c, &col, "amplifier")
        .expect_err("unmet requirement refused");
    assert_eq!(err.code(), "requirement_unmet");
    kit2.equip(&c, &col, "cell").expect("cell equips");
    kit2.equip(&c, &col, "amplifier")
        .expect("amplifier equips once its requirement is met");

    // Slot limit.
    let mut kit3 = Loadout::new(1);
    kit3.equip(&c, &col, "dash").expect("dash equips");
    let err = kit3
        .equip(&c, &col, "shell")
        .expect_err("over-slot refused");
    assert_eq!(err.code(), "slots_full");

    // Duplicate.
    let mut kit4 = Loadout::new(4);
    kit4.equip(&c, &col, "dash").expect("dash equips");
    let err = kit4.equip(&c, &col, "dash").expect_err("duplicate refused");
    assert_eq!(err.code(), "duplicate");

    // Unowned and unknown items.
    let empty = Collection::default();
    let mut kit5 = Loadout::new(4);
    let err = kit5.equip(&c, &empty, "dash").expect_err("unowned refused");
    assert_eq!(err.code(), "not_owned");
    let err = kit5.equip(&c, &col, "bogus").expect_err("unknown refused");
    assert_eq!(err.code(), "unknown_item");
}

#[test]
fn validate_catches_kit_made_illegal_by_unequip() {
    let c = catalog();
    let col = collection(&c);
    let mut kit = Loadout::new(4);
    kit.equip(&c, &col, "cell").expect("cell equips");
    kit.equip(&c, &col, "amplifier").expect("amplifier equips");
    assert!(kit.validate(&c).is_ok());
    assert!(kit.unequip("cell"));
    let err = kit.validate(&c).expect_err("broken requirement caught");
    assert_eq!(err.code(), "requirement_unmet");
    assert!(!kit.unequip("cell"));
}

#[test]
fn determinism_twin_run_and_order_independent_kit() {
    let c = catalog();
    let col = collection(&c);
    let script = ["dash", "cell", "shell"];
    let run = || {
        let mut kit = Loadout::new(3);
        for item in script {
            kit.equip(&c, &col, item).expect("script equips");
        }
        kit
    };
    let first = run();
    let second = run();
    assert_eq!(first, second, "twin-run must produce identical loadouts");
    assert_eq!(first.kit_tags(&c), second.kit_tags(&c));

    // Equip order changes the Vec but never the kit's meaning.
    let mut reordered = Loadout::new(3);
    for item in ["shell", "cell", "dash"] {
        reordered.equip(&c, &col, item).expect("reordered equips");
    }
    assert_eq!(reordered.kit_tags(&c), first.kit_tags(&c));
    assert!(reordered.validate(&c).is_ok());
}
