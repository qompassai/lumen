//! Behavioural probe for the path-constraint evaluator
//! (consumer-coverage flagship slice 2, 2026-12-08). The fixture
//! is a generic, estate-authored skeleton: two chain bones driven
//! along a bezier path attachment by one path constraint whose
//! position timeline crawls 0 -> 0.8 of the path length.
//! Planted controls: with the constraint present the bones must
//! sit ON the arc at t=1; with the constraint array removed (the
//! mutation) the same evaluation must leave them at setup.

use lumen_spine_pose::{read_json, Evaluator};

const FIXTURE: &str = r##"{"animations":{"crawl":{"path":{"follow":{"position":[{"position":0,"time":0},{"position":0.8,"time":1}]}}},"still":{"bones":{"root":{"rotate":[{"angle":0,"time":0}]}}}},"bones":[{"name":"root"},{"length":40,"name":"b1","parent":"root","x":0,"y":0},{"length":40,"name":"b2","parent":"b1","x":40,"y":0}],"path":[{"bones":["b1","b2"],"name":"follow","order":0,"position":0,"positionMode":"percent","rotateMix":1,"rotateMode":"tangent","rotation":0,"spacing":0,"spacingMode":"length","target":"pathslot","translateMix":1}],"skeleton":{"fps":30,"hash":"cc-pathrig","height":80,"spine":"4.2.38","width":140,"x":-20,"y":-20},"skins":[{"attachments":{"link":{"tip":{"height":8,"type":"region","width":8,"x":0,"y":0}},"pathslot":{"curve":{"closed":false,"constantSpeed":true,"lengths":[112.6],"type":"path","vertexCount":4,"vertices":[0,0,30,40,70,40,100,0]}}},"name":"default"}],"slots":[{"attachment":"curve","bone":"root","name":"pathslot"},{"attachment":"tip","bone":"b2","name":"link"}]}"##;
const MUTATED: &str = r##"{"animations": {"crawl": {"path": {"follow": {"position": [{"position": 0, "time": 0}, {"position": 0.8, "time": 1}]}}}, "still": {"bones": {"root": {"rotate": [{"angle": 0, "time": 0}]}}}}, "bones": [{"name": "root"}, {"length": 40, "name": "b1", "parent": "root", "x": 0, "y": 0}, {"length": 40, "name": "b2", "parent": "b1", "x": 40, "y": 0}], "skeleton": {"fps": 30, "hash": "cc-pathrig", "height": 80, "spine": "4.2.38", "width": 140, "x": -20, "y": -20}, "skins": [{"attachments": {"link": {"tip": {"height": 8, "type": "region", "width": 8, "x": 0, "y": 0}}, "pathslot": {"curve": {"closed": false, "constantSpeed": true, "lengths": [112.6], "type": "path", "vertexCount": 4, "vertices": [0, 0, 30, 40, 70, 40, 100, 0]}}}, "name": "default"}], "slots": [{"attachment": "curve", "bone": "root", "name": "pathslot"}, {"attachment": "tip", "bone": "b2", "name": "link"}]}"##;

fn worlds(src: &str, t: f32) -> Vec<(f32, f32)> {
    let skel = read_json(src).expect("fixture parses");
    let anim = skel
        .animations
        .iter()
        .find(|a| a.name == "crawl")
        .expect("crawl anim");
    let ev = Evaluator::new(&skel);
    let frame = ev.evaluate(anim, t);
    frame.world.iter().map(|m| (m.tx, m.ty)).collect()
}

#[test]
fn path_constraint_places_bones_on_the_curve() {
    let w = worlds(FIXTURE, 1.0);
    assert!(
        w[1].0 > 50.0 && w[1].1 > 10.0,
        "b1 on arc at t=1, got {:?}",
        w[1]
    );
    assert!(
        w[2].0 > w[1].0,
        "b2 beyond b1 along the path, got {:?}",
        w[2]
    );
}

#[test]
fn path_constraint_mutation_changes_output() {
    let a = worlds(FIXTURE, 1.0);
    let b = worlds(MUTATED, 1.0);
    assert_ne!(a, b, "removing the path constraint must change the pose");
    assert_eq!(b[1], (0.0, 0.0));
    assert_eq!(b[2], (40.0, 0.0));
}

#[test]
fn path_evaluation_is_deterministic() {
    assert_eq!(worlds(FIXTURE, 0.63), worlds(FIXTURE, 0.63));
}
