//! lumen-loadout — boss-power mix-and-match loadout.
//!
//! The mechanism (Adult Games Week pick, Future Fragments;
//! origin_lane `agw-review-20261201`, content_label `sfw`):
//! defeated bosses yield equipable abilities; abilities combine
//! with powerups into player-built kits; level traversal gates
//! check the built kit, not a fixed ability set.
//!
//! # Semantics parity with the torogao arm
//!
//! This crate is the lumen arm of the same mechanism landed in
//! torogao as `torogao-combat`'s `boss_loadout` module. The core
//! semantics are identical:
//!
//! - a defeated boss yields its ability into the collection;
//! - equipping is bounded by a slot limit and refuses duplicates;
//! - the kit is the union of the equipped items' tag sets;
//! - a traversal gate passes iff its required tag set is a subset
//!   of the kit's tags.
//!
//! Divergences, each deliberate and named in the lane record:
//!
//! - refusals are typed [`LoadoutError`]s with stable codes (the
//!   lumen convention, cf. lumen-composite's `CompositeError`)
//!   instead of the torogao arm's bare `bool`;
//! - powerups are first-class items alongside abilities (the
//!   commission's mechanism text names them; the torogao arm
//!   models abilities only);
//! - combination constraints (conflict pairs and item
//!   requirements) are explicit data in the [`Catalog`], checked
//!   at equip time and re-checkable over a whole kit with
//!   [`Loadout::validate`].
//!
//! # Independence
//!
//! This crate depends on no engine crate and on no third-party
//! crate. Lumen and torogao each bundle and consume the mechanism
//! on their own; neither engine is a runtime dependency of the
//! other.
//!
//! # Determinism contract
//!
//! Every operation is a pure function of the catalog, the
//! collection, and the loadout. Iteration is over `Vec`s in
//! insertion order and `BTreeMap`/`BTreeSet`s only; nothing reads
//! a clock, a random source, or the environment. The same
//! operation sequence always produces the same loadout, and the
//! kit tag set is independent of equip order.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A typed refusal: a stable code plus a human message, in the
/// lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadoutError {
    code: &'static str,
    message: String,
}

impl LoadoutError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> LoadoutError {
        LoadoutError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for LoadoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for LoadoutError {}

/// An equipable ability yielded by a defeated boss. Mirrors the
/// torogao arm's `Ability` field for field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ability {
    pub id: String,
    pub source_boss: String,
    pub tags: BTreeSet<String>,
}

/// An equipable powerup: a non-boss item whose tags combine with
/// ability tags in the same kit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Powerup {
    pub id: String,
    pub tags: BTreeSet<String>,
}

/// The data-driven tables a title authors its loadout game from:
/// abilities by id, powerups by id, conflict pairs (item ids that
/// may not coexist in a kit), and requirements (an item id mapped
/// to the item ids that must also be equipped).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub abilities: BTreeMap<String, Ability>,
    pub powerups: BTreeMap<String, Powerup>,
    pub conflicts: BTreeSet<(String, String)>,
    pub requires: BTreeMap<String, BTreeSet<String>>,
}

impl Catalog {
    /// Registers an ability definition under its id.
    pub fn add_ability(&mut self, ability: Ability) {
        self.abilities.insert(ability.id.clone(), ability);
    }

    /// Registers a powerup definition under its id.
    pub fn add_powerup(&mut self, powerup: Powerup) {
        self.powerups.insert(powerup.id.clone(), powerup);
    }

    /// Declares two items mutually exclusive in a kit. The pair
    /// is stored normalized (sorted), so declaration order does
    /// not matter.
    pub fn add_conflict(&mut self, a: &str, b: &str) {
        let pair = if a <= b {
            (a.to_string(), b.to_string())
        } else {
            (b.to_string(), a.to_string())
        };
        self.conflicts.insert(pair);
    }

    /// Declares that equipping `item` requires `required` to be
    /// equipped in the same kit.
    pub fn add_requirement(&mut self, item: &str, required: &str) {
        self.requires
            .entry(item.to_string())
            .or_default()
            .insert(required.to_string());
    }

    /// The ability a defeated boss yields, if the catalog has one
    /// sourced from that boss.
    pub fn ability_for_boss(&self, boss: &str) -> Option<&Ability> {
        self.abilities.values().find(|a| a.source_boss == boss)
    }

    /// Whether two item ids are declared in conflict.
    pub fn in_conflict(&self, a: &str, b: &str) -> bool {
        let pair = if a <= b {
            (a.to_string(), b.to_string())
        } else {
            (b.to_string(), a.to_string())
        };
        self.conflicts.contains(&pair)
    }
}

/// What the player owns: abilities yielded by defeated bosses and
/// powerups picked up. Owning is what makes an item equipable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    pub abilities: BTreeSet<String>,
    pub powerups: BTreeSet<String>,
}

impl Collection {
    /// A defeated boss yields its ability into the collection.
    /// Returns false when the catalog has no ability sourced
    /// from that boss (an unknown or non-yielding boss).
    pub fn defeat_boss(&mut self, catalog: &Catalog, boss: &str) -> bool {
        match catalog.ability_for_boss(boss) {
            Some(ability) => {
                self.abilities.insert(ability.id.clone());
                true
            }
            None => false,
        }
    }

    /// Picks up a powerup by id. Returns false for an id the
    /// catalog does not define.
    pub fn add_powerup(&mut self, catalog: &Catalog, powerup: &str) -> bool {
        if catalog.powerups.contains_key(powerup) {
            self.powerups.insert(powerup.to_string());
            true
        } else {
            false
        }
    }

    /// Whether an item id (ability or powerup) is owned.
    pub fn owns(&self, item: &str) -> bool {
        self.abilities.contains(item) || self.powerups.contains(item)
    }
}

/// A player-built kit: the equipped items, bounded by `slots`.
/// Abilities and powerups share the one slot budget, extending
/// the torogao arm's ability-only bound.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loadout {
    pub slots: usize,
    pub equipped: Vec<String>,
}

impl Loadout {
    /// A loadout with the given slot limit and nothing equipped.
    pub fn new(slots: usize) -> Loadout {
        Loadout {
            slots,
            equipped: Vec::new(),
        }
    }

    /// Equips an owned item, enforcing every legality rule in
    /// order: known item, owned, not a duplicate, slot limit,
    /// no conflict with an equipped item, requirements met by
    /// the equipped set (the item itself does not count toward
    /// its own requirements). Any refusal leaves the loadout
    /// unchanged.
    pub fn equip(
        &mut self,
        catalog: &Catalog,
        collection: &Collection,
        item: &str,
    ) -> Result<(), LoadoutError> {
        if !catalog.abilities.contains_key(item) && !catalog.powerups.contains_key(item) {
            return Err(LoadoutError::new(
                "unknown_item",
                format!("no ability or powerup with id {item}"),
            ));
        }
        if !collection.owns(item) {
            return Err(LoadoutError::new(
                "not_owned",
                format!("item {item} is not in the collection"),
            ));
        }
        if self.equipped.iter().any(|e| e == item) {
            return Err(LoadoutError::new(
                "duplicate",
                format!("item {item} is already equipped"),
            ));
        }
        if self.equipped.len() >= self.slots {
            return Err(LoadoutError::new(
                "slots_full",
                format!("loadout has {} slots, all filled", self.slots),
            ));
        }
        for other in &self.equipped {
            if catalog.in_conflict(item, other) {
                return Err(LoadoutError::new(
                    "conflict",
                    format!("item {item} conflicts with equipped item {other}"),
                ));
            }
        }
        if let Some(required) = catalog.requires.get(item) {
            for req in required {
                if !self.equipped.iter().any(|e| e == req) {
                    return Err(LoadoutError::new(
                        "requirement_unmet",
                        format!("item {item} requires equipped item {req}"),
                    ));
                }
            }
        }
        self.equipped.push(item.to_string());
        Ok(())
    }

    /// Removes an equipped item. Returns false when it was not
    /// equipped. Unequipping can make a remaining kit illegal
    /// (a requirement may break); [`Loadout::validate`] is the
    /// whole-kit check that catches that.
    pub fn unequip(&mut self, item: &str) -> bool {
        match self.equipped.iter().position(|e| e == item) {
            Some(pos) => {
                self.equipped.remove(pos);
                true
            }
            None => false,
        }
    }

    /// The kit: the union of every equipped item's tag set.
    /// Identical in meaning to the torogao arm's `kit_tags`.
    pub fn kit_tags(&self, catalog: &Catalog) -> BTreeSet<String> {
        let mut tags = BTreeSet::new();
        for item in &self.equipped {
            if let Some(ability) = catalog.abilities.get(item) {
                tags.extend(ability.tags.iter().cloned());
            }
            if let Some(powerup) = catalog.powerups.get(item) {
                tags.extend(powerup.tags.iter().cloned());
            }
        }
        tags
    }

    /// Traversal gates check the built kit, not a fixed ability
    /// set: the gate passes iff every required tag is in the kit.
    pub fn passes_gate(&self, catalog: &Catalog, required: &BTreeSet<String>) -> bool {
        required.is_subset(&self.kit_tags(catalog))
    }

    /// Re-checks the whole equipped kit against every legality
    /// rule (slot limit, duplicates, conflicts, requirements).
    /// This is the check that catches kits made illegal after
    /// the fact, e.g. by an unequip that broke a requirement.
    pub fn validate(&self, catalog: &Catalog) -> Result<(), LoadoutError> {
        if self.equipped.len() > self.slots {
            return Err(LoadoutError::new(
                "slots_full",
                format!(
                    "loadout equips {} items in {} slots",
                    self.equipped.len(),
                    self.slots
                ),
            ));
        }
        let mut seen = BTreeSet::new();
        for item in &self.equipped {
            if !seen.insert(item.clone()) {
                return Err(LoadoutError::new(
                    "duplicate",
                    format!("item {item} is equipped more than once"),
                ));
            }
        }
        for (i, a) in self.equipped.iter().enumerate() {
            for b in &self.equipped[i + 1..] {
                if catalog.in_conflict(a, b) {
                    return Err(LoadoutError::new(
                        "conflict",
                        format!("items {a} and {b} conflict"),
                    ));
                }
            }
            if let Some(required) = catalog.requires.get(a) {
                for req in required {
                    if !self.equipped.iter().any(|e| e == req) {
                        return Err(LoadoutError::new(
                            "requirement_unmet",
                            format!("item {a} requires equipped item {req}"),
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// A named traversal gate: the tag set a built kit must cover.
/// Gate tables are data (`BTreeMap<String, TraversalGate>`),
/// authored per title like the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraversalGate {
    pub id: String,
    pub required: BTreeSet<String>,
}

impl TraversalGate {
    /// Whether the loadout's built kit passes this gate.
    pub fn passes(&self, loadout: &Loadout, catalog: &Catalog) -> bool {
        loadout.passes_gate(catalog, &self.required)
    }
}
