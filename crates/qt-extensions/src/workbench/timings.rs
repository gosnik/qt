//! Opt-in CPU measurements. Never change worker policy or cache keys in production.
use super::script::{self, Modules};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(super) const SAMPLES: usize = 31;
#[derive(Default)]
pub(super) struct Samples(Vec<Duration>);

impl Samples {
    pub(super) fn time<T>(&mut self, operation: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = std::hint::black_box(operation());
        self.0.push(start.elapsed());
        result
    }

    pub(super) fn report(mut self, label: &str) {
        assert_eq!(self.0.len(), SAMPLES);
        self.0.sort_unstable();
        let total: Duration = self.0.iter().sum();
        eprintln!(
            "{label} n={SAMPLES} median={:.2}us p95={:.2}us {:.0} calls/s",
            self.0[SAMPLES / 2].as_secs_f64() * 1e6,
            self.0[(95 * SAMPLES).div_ceil(100) - 1].as_secs_f64() * 1e6,
            SAMPLES as f64 / total.as_secs_f64()
        );
    }
}

#[test]
#[ignore = "run alone to measure cold and cached script execution"]
fn script_timings() -> anyhow::Result<()> {
    assert!(!super::script_worker::enabled());
    for (name, source, modules, grant) in [
        (
            "development",
            include_str!("../../../../examples/workbenches/development/init.rhai"),
            Modules::new(),
            "graph.calls.read",
        ),
        (
            "novelist",
            include_str!("../../../../examples/workbenches/novelist/init.rhai"),
            vec![(
                "views.rhai".into(),
                include_str!("../../../../examples/workbenches/novelist/views.rhai").into(),
            )],
            "graph.story.read",
        ),
    ] {
        let grants = BTreeSet::from([grant.into(), "layout.compose".into()]);
        let mut cold = Samples::default();
        let mut warm = Samples::default();
        for i in 0..SAMPLES {
            let lock = format!("timing-{i}");
            let run = || script::register(source, &modules, &lock, &grants);
            let first = cold.time(run)?;
            assert!(!script::take_hit());
            let second = warm.time(run)?;
            assert!(script::take_hit());
            assert_eq!(serde_json::to_value(first)?, serde_json::to_value(second)?);
        }
        cold.report(&format!("{name} cold"));
        warm.report(&format!("{name} cached"));
    }
    let source =
        "fn run(ctx) { let nodes = []; for i in 0..ctx.count { nodes.push([i, i*4]); } nodes }";
    let modules = Modules::new();
    let grants = BTreeSet::new();
    let cancelled = AtomicBool::default();
    for count in [1, 80] {
        let input = json!({"count": count});
        let run = || script::command(source, &modules, "timing", &grants, &input, &cancelled);
        let expected = run()?;
        let mut rhai = Samples::default();
        let mut rust = Samples::default();
        for _ in 0..SAMPLES {
            let result = rhai.time(run)?;
            assert!(script::take_hit());
            let direct = rust.time(|| {
                let n = input["count"].as_i64().unwrap();
                let nodes = Value::Array((0..n).map(|i| json!([i, i * 4])).collect());
                assert!(serde_json::to_vec(&nodes).unwrap().len() <= 64 * 1024);
                nodes
            });
            assert_eq!(result, direct);
            assert_eq!(result, expected);
        }
        rhai.report(&format!("Rhai {count}"));
        rust.report(&format!("Rust {count}"));
    }
    Ok(())
}
