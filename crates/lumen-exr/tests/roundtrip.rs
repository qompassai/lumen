//! Verifier controls for the mastering writer (verifier
//! clause): the numeric round-trip read-back and twin-run
//! byte-identity are the named verifiers; every control here
//! is a planted case the verifier must catch or confirm.

use lumen_exr::{
    FloatDepth, FloatFrame, FrameMetadata, MasterCompression, MasteringSettings, read_frame,
    sha256_hex, write_frame, write_sequence,
};

const FREEZE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn metadata(frame: u32) -> FrameMetadata {
    FrameMetadata::new(frame, "trial-scene", FREEZE).expect("metadata builds")
}

/// A 4x2 frame whose values are all exactly representable
/// in half float, including out-of-range (>1, <0) entries.
fn stated_frame() -> FloatFrame {
    let pixels = vec![
        [0.5, 0.25, 1.0, 1.0],
        [2.5, -0.25, 0.0, 0.5],
        [17.0, 0.125, 0.75, 1.0],
        [0.0, 0.0, 0.0, 0.0],
        [1.5, 2.0, 3.25, 0.75],
        [0.0625, 0.5, 0.5, 1.0],
        [4.0, 1.0, 0.5, 0.25],
        [0.875, 0.375, 2.25, 1.0],
    ];
    FloatFrame::new(4, 2, pixels).expect("frame builds")
}

fn settings(depth: FloatDepth, compression: MasterCompression) -> MasteringSettings {
    MasteringSettings { depth, compression }
}

#[test]
fn round_trip_half_preserves_stated_values() {
    let frame = stated_frame();
    let bytes = write_frame(
        &frame,
        &metadata(7),
        &settings(FloatDepth::Half, MasterCompression::Zip),
    )
    .expect("write succeeds");
    let back = read_frame(&bytes).expect("read-back succeeds");
    assert_eq!(back.metadata, metadata(7));
    assert_eq!(back.settings.depth, FloatDepth::Half);
    assert_eq!(back.settings.compression, MasterCompression::Zip);
    // Every stated value is half-representable, so the
    // read-back must match to half precision (exact here).
    for (want, got) in frame.pixels().iter().zip(back.frame.pixels()) {
        for (w, g) in want.iter().zip(got) {
            assert!(
                (w - g).abs() <= 1e-3,
                "value drift: stated {w}, read back {g}"
            );
        }
    }
}

#[test]
fn round_trip_float_is_bit_exact_and_preserves_out_of_range() {
    let frame = stated_frame();
    let bytes = write_frame(
        &frame,
        &metadata(3),
        &settings(FloatDepth::Float32, MasterCompression::Piz),
    )
    .expect("write succeeds");
    let back = read_frame(&bytes).expect("read-back succeeds");
    assert_eq!(back.settings.compression, MasterCompression::Piz);
    // Bit-exact, including the out-of-range values 2.5,
    // -0.25, 17.0, 3.25: preserved, never clamped.
    assert_eq!(back.frame.pixels(), frame.pixels());
    assert_eq!(back.frame.pixel(1, 0), [2.5, -0.25, 0.0, 0.5]);
    assert_eq!(back.frame.pixel(2, 0), [17.0, 0.125, 0.75, 1.0]);
}

#[test]
fn twin_run_is_byte_identical() {
    let frame = stated_frame();
    for depth in [FloatDepth::Half, FloatDepth::Float32] {
        for compression in [
            MasterCompression::Zip,
            MasterCompression::Piz,
            MasterCompression::None,
        ] {
            let a = write_frame(&frame, &metadata(1), &settings(depth, compression))
                .expect("first write");
            let b = write_frame(&frame, &metadata(1), &settings(depth, compression))
                .expect("second write");
            assert_eq!(
                a,
                b,
                "twin-run bytes differ at depth={} compression={}",
                depth.name(),
                compression.name()
            );
            assert_eq!(sha256_hex(&a), sha256_hex(&b));
        }
    }
}

#[test]
fn planted_non_finite_is_refused() {
    let mut pixels = vec![[0.5f32; 4]; 4];
    pixels[2] = [f32::NAN, 0.0, 0.0, 1.0];
    let error = FloatFrame::new(2, 2, pixels).expect_err("NaN must be refused");
    assert_eq!(error.code(), "LMN-EXR-002");
    let mut pixels = vec![[0.5f32; 4]; 4];
    pixels[0] = [f32::INFINITY, 0.0, 0.0, 1.0];
    let error = FloatFrame::new(2, 2, pixels).expect_err("infinity must be refused");
    assert_eq!(error.code(), "LMN-EXR-002");
}

#[test]
fn planted_half_overflow_is_refused_not_clamped() {
    let frame = FloatFrame::filled(2, 2, [70000.0, 0.0, 0.0, 1.0]).expect("frame builds");
    let error = write_frame(
        &frame,
        &metadata(0),
        &settings(FloatDepth::Half, MasterCompression::Zip),
    )
    .expect_err("half overflow must be refused");
    assert_eq!(error.code(), "LMN-EXR-003");
    // The same frame at f32 depth writes and reads back
    // exactly: out-of-range is preserved where the depth
    // can hold it.
    let bytes = write_frame(
        &frame,
        &metadata(0),
        &settings(FloatDepth::Float32, MasterCompression::Zip),
    )
    .expect("f32 write succeeds");
    let back = read_frame(&bytes).expect("read-back succeeds");
    assert_eq!(back.frame.pixel(0, 0), [70000.0, 0.0, 0.0, 1.0]);
}

#[test]
fn planted_bad_metadata_is_refused() {
    let error = FrameMetadata::new(0, "trial-scene", "not-a-hash")
        .expect_err("bad freeze hash must be refused");
    assert_eq!(error.code(), "LMN-EXR-001");
    let error =
        FrameMetadata::new(0, "bad scene!", FREEZE).expect_err("bad scene id must be refused");
    assert_eq!(error.code(), "LMN-EXR-001");
}

#[test]
fn sequence_writes_named_frames_with_manifest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let frames: Vec<(FloatFrame, FrameMetadata)> = (0..3)
        .map(|n| {
            (
                FloatFrame::filled(2, 2, [n as f32 * 0.5, 0.25, 1.0, 1.0]).expect("frame"),
                metadata(n),
            )
        })
        .collect();
    let entries = write_sequence(
        &frames,
        dir.path(),
        &settings(FloatDepth::Half, MasterCompression::Zip),
    )
    .expect("sequence writes");
    assert_eq!(entries.len(), 3);
    for (n, entry) in entries.iter().enumerate() {
        assert_eq!(entry.frame_number, n as u32);
        assert_eq!(
            entry.file_name,
            format!("trial-scene.{:06}.exr", entry.frame_number)
        );
        let bytes = std::fs::read(dir.path().join(&entry.file_name)).expect("frame file exists");
        assert_eq!(sha256_hex(&bytes), entry.sha256);
        let back = read_frame(&bytes).expect("frame reads back");
        assert_eq!(back.metadata.frame_number, n as u32);
        assert_eq!(back.frame.pixel(0, 0)[0], n as f32 * 0.5);
    }
    // A duplicate frame number is refused before writing.
    let dup = vec![(stated_frame(), metadata(1)), (stated_frame(), metadata(1))];
    let other = tempfile::tempdir().expect("tempdir");
    let error = write_sequence(
        &dup,
        other.path(),
        &settings(FloatDepth::Half, MasterCompression::Zip),
    )
    .expect_err("duplicate frame numbers must be refused");
    assert_eq!(error.code(), "LMN-EXR-001");
    assert!(
        std::fs::read_dir(other.path()).expect("dir reads").count() == 0,
        "nothing may be written when the sequence is refused"
    );
}
