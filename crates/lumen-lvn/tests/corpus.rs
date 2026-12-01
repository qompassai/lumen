//! The reference corpus for `lvn-script/1`: half validation,
//! half adversarial. Every gate ships its positive control in
//! the same session shape — valid sources compile and run
//! (controls), adversarial sources refuse by name, and twin
//! runs must be byte-identical.

use lumen_lvn::canon::{Json, format_float, parse_document};
use lumen_lvn::{Evaluator, Event, Input, Value, compile_sources};

fn valid(name: &str) -> String {
    match name {
        "paper_cranes" => include_str!("corpus/valid/paper_cranes.lvn").to_string(),
        "gather_sugar" => include_str!("corpus/valid/gather_sugar.lvn").to_string(),
        "gather_explicit" => include_str!("corpus/valid/gather_explicit.lvn").to_string(),
        "variation" => include_str!("corpus/valid/variation.lvn").to_string(),
        "staging" => include_str!("corpus/valid/staging.lvn").to_string(),
        "nosave_region" => include_str!("corpus/valid/nosave_region.lvn").to_string(),
        other => panic!("unknown valid corpus entry {other}"),
    }
}

fn adversarial(name: &str) -> String {
    match name {
        "fallthrough" => include_str!("corpus/adversarial/fallthrough.lvn").to_string(),
        "undeclared_var" => include_str!("corpus/adversarial/undeclared_var.lvn").to_string(),
        "nonshared_flow" => include_str!("corpus/adversarial/nonshared_flow.lvn").to_string(),
        "gather_norejoin" => include_str!("corpus/adversarial/gather_norejoin.lvn").to_string(),
        "bad_format" => include_str!("corpus/adversarial/bad_format.lvn").to_string(),
        "undeclared_expression" => {
            include_str!("corpus/adversarial/undeclared_expression.lvn").to_string()
        }
        "reserved_name" => include_str!("corpus/adversarial/reserved_name.lvn").to_string(),
        "duplicate_label" => include_str!("corpus/adversarial/duplicate_label.lvn").to_string(),
        "unknown_label" => include_str!("corpus/adversarial/unknown_label.lvn").to_string(),
        other => panic!("unknown adversarial corpus entry {other}"),
    }
}

fn compile_one(source: &str) -> Result<lumen_lvn::FrozenDoc, lumen_lvn::LvnError> {
    compile_sources(&[("test.lvn", source)])
}

/// Drive an evaluator through scripted inputs, collecting the
/// event trace as debug strings.
fn run_trace(
    frozen: &lumen_lvn::FrozenDoc,
    inputs: &[Input],
) -> Result<Vec<String>, lumen_lvn::LvnError> {
    let mut ev = Evaluator::new(frozen)?;
    let mut trace = Vec::new();
    for input in inputs {
        let event = ev.next_event(*input)?;
        trace.push(format!("{event:?}"));
        if matches!(event, Event::Ended) {
            break;
        }
    }
    Ok(trace)
}

fn texts(trace: &[String]) -> Vec<String> {
    trace
        .iter()
        .filter(|line| line.contains("Text"))
        .cloned()
        .collect()
}

/// Drive an evaluator and collect only the rendered text of
/// each say — the surface on which gather sugar and its
/// explicit label expansion must agree (statement ids
/// legitimately differ between the two forms).
fn run_texts(
    frozen: &lumen_lvn::FrozenDoc,
    inputs: &[Input],
) -> Result<Vec<String>, lumen_lvn::LvnError> {
    let mut ev = Evaluator::new(frozen)?;
    let mut out = Vec::new();
    for input in inputs {
        let event = ev.next_event(*input)?;
        let ended = matches!(event, Event::Ended);
        if let Event::Text { text, .. } = event {
            out.push(text);
        }
        if ended {
            break;
        }
    }
    Ok(out)
}

// ---------- validation: compilation determinism ----------

#[test]
fn valid_corpus_compiles_twin_identical() {
    for name in [
        "paper_cranes",
        "gather_sugar",
        "gather_explicit",
        "variation",
        "staging",
        "nosave_region",
    ] {
        let source = valid(name);
        let a = compile_one(&source).unwrap_or_else(|e| panic!("{name}: {e}"));
        let b = compile_one(&source).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(a.bytes, b.bytes, "{name}: twin compilations differ");
        assert_eq!(a.build_hash, b.build_hash);
        // The build hash is over the canonical bytes.
        assert_eq!(
            lumen_lvn::eval::verify_build_bytes(&a.bytes).unwrap(),
            a.build_hash,
            "{name}: build bytes do not verify"
        );
        // The spec canon pin rides in every frozen document.
        let pin = a
            .doc
            .get("lumen")
            .and_then(|l| l.get("spec"))
            .and_then(Json::as_str)
            .unwrap_or("");
        assert_eq!(pin, lumen_lvn::compile::SPEC_SHA256, "{name}: spec pin");
    }
}

// ---------- validation: paper cranes playthrough ----------

#[test]
fn paper_cranes_train_path() {
    let frozen = compile_one(&valid("paper_cranes")).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    // At the opening anchor a save is valid immediately.
    assert_eq!(ev.at_anchor().as_deref(), Some("platform"));
    let inputs = [
        Input::Advance, // Anchor(platform)
        Input::Advance, // narration
        Input::Advance, // rin: cutting it close
        Input::Advance, // rin smile: saved you a seat
        Input::Advance, // Choices
        Input::Choose(0),
        Input::Advance, // Anchor(train_ride)
        Input::Advance, // rin worried
        Input::Advance, // Ended
    ];
    let mut events = Vec::new();
    for input in inputs {
        events.push(ev.next_event(input).unwrap());
    }
    assert!(matches!(events[0], Event::Anchor { .. }));
    assert!(matches!(events[4], Event::Choices { .. }));
    assert!(matches!(events[5], Event::Anchor { .. }));
    assert!(matches!(events.last(), Some(Event::Ended)));
    assert_eq!(ev.var("f.money"), Some(&Value::Int(200)));
    assert_eq!(ev.var("f.took_train"), Some(&Value::Bool(true)));
    assert_eq!(ev.stage().background.as_deref(), Some("train_window"));
    let rin = ev.stage().actors.get("rin").unwrap();
    assert_eq!(rin, &("center".to_string(), "worried".to_string()));
}

#[test]
fn paper_cranes_wait_path_and_save_restore() {
    let frozen = compile_one(&valid("paper_cranes")).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    for input in [
        Input::Advance,
        Input::Advance,
        Input::Advance,
        Input::Advance,
        Input::Advance,
    ] {
        ev.next_event(input).unwrap();
    }
    let event = ev.next_event(Input::Choose(1)).unwrap();
    assert!(matches!(event, Event::Anchor { .. }));
    // Save at the platform_wait anchor, run out, restore,
    // and the continuation must be identical.
    let save = ev.save().unwrap();
    let tail_a = run_from(&frozen, &mut ev);
    let mut restored = Evaluator::new(&frozen).unwrap();
    restored.restore(&save).unwrap();
    // The restored evaluator rests on the anchor and reports
    // it once before continuing — consume that report.
    let re_anchor = restored.next_event(Input::Advance).unwrap();
    assert!(matches!(re_anchor, Event::Anchor { .. }));
    let tail_b = run_from(&frozen, &mut restored);
    assert_eq!(tail_a, tail_b);
    assert_eq!(restored.var("f.money"), Some(&Value::Int(600)));
}

fn run_from(_frozen: &lumen_lvn::FrozenDoc, ev: &mut Evaluator) -> Vec<String> {
    let mut trace = Vec::new();
    loop {
        let event = ev.next_event(Input::Advance).unwrap();
        trace.push(format!("{event:?}"));
        if matches!(event, Event::Ended) {
            break;
        }
    }
    trace
}

// ---------- validation: gather equivalence ----------

#[test]
fn gather_sugar_matches_explicit_labels() {
    let sugar = compile_one(&valid("gather_sugar")).unwrap();
    let explicit = compile_one(&valid("gather_explicit")).unwrap();
    for choice in [0usize, 1usize] {
        let inputs = [
            Input::Advance, // Anchor(start)
            Input::Advance, // "Before the choice."
            Input::Advance, // Choices
            Input::Choose(choice),
            Input::Advance, // branch text (sugar) / branch text
            Input::Advance, // rejoined text / Anchor(rejoined)
            Input::Advance, // (explicit: rejoined text)
            Input::Advance, // Ended
            Input::Advance,
        ];
        let sugar_texts = run_texts(&sugar, &inputs).unwrap();
        let explicit_texts = run_texts(&explicit, &inputs).unwrap();
        // Equivalence is judged on the rendered text stream
        // and the resulting state — the sugar desugars to
        // labels, so the stories must read identically.
        assert_eq!(
            sugar_texts, explicit_texts,
            "choice {choice}: gather sugar diverges from explicit labels"
        );
    }
    // And the state agrees: greeting sets f.met.
    let mut ev = Evaluator::new(&sugar).unwrap();
    for input in [
        Input::Advance,
        Input::Advance,
        Input::Advance,
        Input::Choose(0),
        Input::Advance,
        Input::Advance,
    ] {
        ev.next_event(input).unwrap();
    }
    assert_eq!(ev.var("f.met"), Some(&Value::Bool(true)));
}

// ---------- validation: seeded variation ----------

#[test]
fn variation_is_deterministic_and_cycles() {
    let frozen = compile_one(&valid("variation")).unwrap();
    let inputs = vec![Input::Advance; 16];
    let a = run_trace(&frozen, &inputs).unwrap();
    let b = run_trace(&frozen, &inputs).unwrap();
    assert_eq!(a, b, "twin runs of a seeded-variation story differ");
    let shown = texts(&a);
    assert_eq!(shown.len(), 4);
    assert!(shown[0].contains("cedar"), "cycle 0: {}", shown[0]);
    assert!(shown[1].contains("rain"), "cycle 1: {}", shown[1]);
    assert!(shown[2].contains("dust"), "cycle 2: {}", shown[2]);
    assert!(shown[3].contains("cedar"), "cycle wraps: {}", shown[3]);
}

#[test]
fn variation_save_restore_continues_identically() {
    let frozen = compile_one(&valid("variation")).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    ev.next_event(Input::Advance).unwrap(); // Anchor
    let first = ev.next_event(Input::Advance).unwrap(); // Text 1
    // Loop jumps back to the anchor; the Anchor event is the
    // save point.
    let anchor = ev.next_event(Input::Advance).unwrap();
    assert!(matches!(anchor, Event::Anchor { .. }), "got {anchor:?}");
    let save = ev.save().unwrap();
    let mut tail_a = vec![format!("{first:?}")];
    loop {
        let event = ev.next_event(Input::Advance).unwrap();
        tail_a.push(format!("{event:?}"));
        if matches!(event, Event::Ended) {
            break;
        }
    }
    let mut restored = Evaluator::new(&frozen).unwrap();
    restored.restore(&save).unwrap();
    let re_anchor = restored.next_event(Input::Advance).unwrap();
    assert!(matches!(re_anchor, Event::Anchor { .. }));
    let mut tail_b = vec![format!("{first:?}")];
    loop {
        let event = restored.next_event(Input::Advance).unwrap();
        tail_b.push(format!("{event:?}"));
        if matches!(event, Event::Ended) {
            break;
        }
    }
    assert_eq!(tail_a, tail_b, "restored variation run diverges");
}

// ---------- validation: staging ----------

#[test]
fn staging_commits_and_calls() {
    let frozen = compile_one(&valid("staging")).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    ev.next_event(Input::Advance).unwrap(); // Anchor(hall)
    let hello = ev.next_event(Input::Advance).unwrap();
    match &hello {
        Event::Text { text, .. } => {
            assert_eq!(text, "Hello, Rin. Visit 1.");
        }
        other => panic!("expected text, got {other:?}"),
    }
    assert_eq!(ev.stage().background.as_deref(), Some("hall_bg"));
    assert_eq!(
        ev.stage().actors.get("rin"),
        Some(&("left".to_string(), "neutral".to_string()))
    );
    let first = ev.next_event(Input::Advance).unwrap();
    match &first {
        Event::Text { text, .. } => assert_eq!(text, "First time."),
        other => panic!("expected else-branch text, got {other:?}"),
    }
    // call bell / return, sound on 2, sf.clears, jump done.
    let anchor = ev.next_event(Input::Advance).unwrap();
    assert!(matches!(anchor, Event::Anchor { .. }), "got {anchor:?}");
    // Arriving at the anchor committed the pending sounds.
    assert_eq!(ev.stage().sounds.get(&1).map(String::as_str), Some("bell"));
    assert_eq!(
        ev.stage().sounds.get(&2).map(String::as_str),
        Some("bell_chime")
    );
    assert_eq!(ev.var("sf.clears"), Some(&Value::Int(1)));
    let done = ev.next_event(Input::Advance).unwrap();
    match &done {
        Event::Text { text, .. } => assert_eq!(text, "Done."),
        other => panic!("expected done text, got {other:?}"),
    }
    assert!(ev.stage().actors.is_empty(), "hide committed at the say");
    let end = ev.next_event(Input::Advance).unwrap();
    assert!(matches!(end, Event::Ended));
}

// ---------- adversarial: compile refusals ----------

#[test]
fn adversarial_corpus_refuses_by_name() {
    let cases = [
        ("fallthrough", "FallThroughBlock"),
        ("undeclared_var", "UndeclaredVariable"),
        ("nonshared_flow", "NonSharedFlowCondition"),
        ("gather_norejoin", "GatherWithoutRejoin"),
        ("bad_format", "UnsupportedFormat"),
        ("undeclared_expression", "UndeclaredExpression"),
        ("reserved_name", "ReservedName"),
        ("duplicate_label", "DuplicateLabel"),
        ("unknown_label", "UnknownLabel"),
    ];
    for (name, refusal) in cases {
        let source = adversarial(name);
        match compile_one(&source) {
            Ok(_) => panic!("{name}: compiled but must refuse with {refusal}"),
            Err(err) => assert_eq!(err.name, refusal, "{name}: wrong refusal"),
        }
    }
}

#[test]
fn adversarial_deep_nesting_refuses() {
    // 40 nested `if`s over a shared bool — past the bound of 32.
    let mut source =
        String::from("@format lvn-script/1\n\n@state\n    f.b: bool = true shared\n\n* s\n");
    let depth = 40;
    for level in 0..depth {
        source.push_str(&"    ".repeat(level + 1));
        source.push_str("if f.b:\n");
    }
    source.push_str(&"    ".repeat(depth + 1));
    source.push_str("\"deep.\"\n");
    source.push_str("    ");
    source.push_str("end\n");
    match compile_one(&source) {
        Ok(_) => panic!("deep nesting compiled but must refuse"),
        Err(err) => assert_eq!(err.name, "NestingTooDeep"),
    }
}

// ---------- adversarial: save integrity ----------

#[test]
fn save_from_another_build_refuses() {
    let a = compile_one(&valid("paper_cranes")).unwrap();
    let mut changed = valid("paper_cranes");
    changed = changed.replace("Paper Cranes", "Paper Cranes II");
    let b = compile_one(&changed).unwrap();
    assert_ne!(a.build_hash, b.build_hash);
    let ev = Evaluator::new(&a).unwrap();
    let save = ev.save().unwrap();
    let mut other = Evaluator::new(&b).unwrap();
    match other.restore(&save) {
        Ok(_) => panic!("cross-build restore must refuse"),
        Err(err) => assert_eq!(err.name, "BuildMismatch"),
    }
    // A tampered build field refuses the same way.
    let tampered = save.replace(&a.build_hash, &"0".repeat(64));
    let mut ev2 = Evaluator::new(&a).unwrap();
    match ev2.restore(&tampered) {
        Ok(_) => panic!("tampered save must refuse"),
        Err(err) => assert_eq!(err.name, "BuildMismatch"),
    }
    // A future save format refuses by name.
    let future = save.replace("lvn-save/1", "lvn-save/2");
    match ev2.restore(&future) {
        Ok(_) => panic!("future save format must refuse"),
        Err(err) => assert_eq!(err.name, "UnsupportedFormat"),
    }
}

#[test]
fn inert_anchor_refuses_save() {
    let frozen = compile_one(&valid("nosave_region")).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    ev.next_event(Input::Advance).unwrap(); // Anchor(gate)
    let anchor = ev.next_event(Input::Advance).unwrap(); // Anchor(vault)
    assert!(matches!(anchor, Event::Anchor { .. }));
    assert_eq!(ev.at_anchor(), None, "inert anchor must not offer a save");
    match ev.save() {
        Ok(_) => panic!("save at an inert anchor must refuse"),
        Err(err) => assert_eq!(err.name, "AnchorInert"),
    }
}

// ---------- adversarial: runtime refusals ----------

#[test]
fn runtime_division_by_zero_refuses() {
    let source = "@format lvn-script/1\n\n@state\n    f.x: int = 0\n    f.y: int = 3\n\n* s\n    set f.x = 10 / (f.y - f.y)\n    end\n";
    let frozen = compile_one(source).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    match ev.next_event(Input::Advance) {
        Ok(_) => panic!("division by zero must refuse"),
        Err(err) => assert_eq!(err.name, "DivisionByZero"),
    }
}

#[test]
fn runtime_overflow_refuses() {
    let source = "@format lvn-script/1\n\n@state\n    f.big: int = 9223372036854775807\n\n* s\n    set f.big = f.big + 1\n    end\n";
    let frozen = compile_one(source).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    match ev.next_event(Input::Advance) {
        Ok(_) => panic!("overflow must refuse"),
        Err(err) => assert_eq!(err.name, "ArithmeticOverflow"),
    }
}

// ---------- canonical serialization controls ----------

#[test]
fn canonical_floats_round_trip() {
    // Rust's Display is the canonical rendering: shortest
    // round-trip decimal, never exponent form (1e300 renders
    // as its full decimal expansion and still round-trips
    // bit-exactly).
    for (value, rendered) in [
        (0.1f64, "0.1"),
        (400.0, "400"),
        (-0.5, "-0.5"),
        (std::f64::consts::PI, "3.141592653589793"),
    ] {
        assert_eq!(format_float(value), rendered, "format {value}");
        let parsed = parse_document(rendered).unwrap();
        match parsed {
            Json::Float(v) => assert_eq!(v.to_bits(), value.to_bits()),
            Json::Int(v) => assert_eq!(v as f64, value),
            other => panic!("parsed {rendered} as {other:?}"),
        }
    }
    // Extreme magnitudes round-trip bit-exactly too.
    let big = parse_document(&format_float(1e300)).unwrap();
    match big {
        Json::Float(v) => assert_eq!(v.to_bits(), 1e300f64.to_bits()),
        other => panic!("1e300 parsed as {other:?}"),
    }
}

#[test]
fn canonical_objects_sort_keys_and_refuse_duplicates() {
    let doc = parse_document("{\"b\":1,\"a\":2}").unwrap();
    assert_eq!(doc.to_canonical(), "{\"a\":2,\"b\":1}");
    match parse_document("{\"a\":1,\"a\":2}") {
        Ok(_) => panic!("duplicate keys must refuse"),
        Err(err) => assert_eq!(err.name, "MalformedDocument"),
    }
}
