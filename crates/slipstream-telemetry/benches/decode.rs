//! Per-row decode cost (budget: well under 0.1 ms per 60 Hz frame).
//!
//! `cargo bench -p slipstream-telemetry --features test-support --bench decode`

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use slipstream_model::input::VarKind;
use slipstream_telemetry::FrameDecoder;
use slipstream_telemetry::test_support::{fill_sample_row, sample_builder};

fn decode(c: &mut Criterion) {
    // The sample layout (~70 variables incl. 10 field arrays), padded to the
    // ~290 variables a real car publishes so the VarTable cost is realistic.
    let mut builder = sample_builder();
    for ix in 0..220 {
        builder = builder.var(&format!("Extra{ix}"), VarKind::Float, 1, "");
    }
    builder.frame(|row| fill_sample_row(row, 600));
    let decoder = FrameDecoder::new(builder.layout(), builder.row_len());
    let row = builder.frames()[0].clone();

    c.bench_function("decode_row_290_vars", |b| {
        b.iter(|| black_box(decoder.decode(black_box(&row))));
    });
}

criterion_group!(benches, decode);
criterion_main!(benches);
