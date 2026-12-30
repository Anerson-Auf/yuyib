use super::*;
use crate::reference::{measure::Recorder, options::parse};
use yuyib::render::{GpuTimingMode, GpuTimingUnavailable};

fn opts(flags: &str) -> Options {
    parse(flags.split_whitespace().map(Into::into)).unwrap()
}

fn sample(cpu: u64, gpu: Option<u64>) -> Sample {
    let metric = |ns| FrameTimePercentiles {
        samples: FRAMES,
        p50: Duration::from_nanos(ns / 2),
        p95: Duration::from_nanos(ns),
        p99: Duration::from_nanos(ns + 1),
    };
    Sample {
        scene: Shot::Courtyard,
        run: 1,
        measured: Measurements {
            first_frame: WARMUP as u64 + 1,
            last_frame: (WARMUP + FRAMES) as u64,
            draw: Default::default(),
            cpu: metric(cpu),
            gpu: gpu.map(metric),
            readback: FrameTimePercentiles {
                samples: READBACKS,
                ..metric(20_000_000)
            },
        },
        grids: Vec::new(),
        controls: Vec::new(),
    }
}

fn active() -> Report {
    Report {
        timestamps: Some(GpuTimingStatus::Active {
            mode: GpuTimingMode::Frame,
            period_ns: 1.0,
        }),
        ..Report::default()
    }
}

#[test]
fn equality_passes_even_if_readback_and_p99_are_more_expensive() -> Result<()> {
    let mut report = active();
    let options = opts("--json --cpu-p95-ms 1 --gpu-p95-ms 0.1");
    report.record(&options, &sample(1_000_000, Some(100_000)))?;
    let doc = report.document(&options, None);
    assert_eq!(doc["status"], "ok");
    assert_eq!(doc["violations"], json!([]));
    assert_eq!(doc["results"][0]["gpu"]["p99_ns"], 100_001);
    assert_eq!(doc["results"][0]["cpu_readback"]["p95_ns"], 20_000_000);
    Ok(())
}

#[test]
fn one_nanosecond_over_budget_is_kept_across_later_runs() -> Result<()> {
    let options = opts("--json --runs 2 --cpu-p95-ms 1 --gpu-p95-ms 0.1");
    let mut report = active();
    report.record(&options, &sample(1_000_001, Some(100_001)))?;
    let mut next = sample(10, Some(20));
    next.run = 2;
    report.record(&options, &next)?;
    let doc = report.document(&options, None);
    assert_eq!(doc["status"], "budget_exceeded");
    assert_eq!(doc["results"].as_array().unwrap().len(), 2);
    assert_eq!(
        doc["violations"],
        json!([
            {"scene":"Courtyard","run":1,"metric":"cpu_render","actual_ns":1_000_001,"limit_ns":1_000_000},
            {"scene":"Courtyard","run":1,"metric":"gpu","actual_ns":100_001,"limit_ns":100_000}
        ])
    );
    assert_eq!(report.status(&options, Some("resize")), Status::Error);
    Ok(())
}

#[test]
fn missing_timestamps_are_distinct_from_device_failure_and_budget_failure() -> Result<()> {
    let missing = GpuTimingStatus::Unavailable(GpuTimingUnavailable::MissingEncoderTimestamps);
    let mut report = Report {
        timestamps: Some(missing),
        ..Report::default()
    };
    let cpu_only = opts("--json --cpu-p95-ms 1");
    report.record(&cpu_only, &sample(100, None))?;
    let doc = report.document(&cpu_only, None);
    assert_eq!(doc["status"], "ok");
    assert_eq!(doc["timestamps"]["reason"], "MissingEncoderTimestamps");
    assert_eq!(doc["results"][0]["gpu"], Value::Null);
    assert_eq!(doc["results"][0]["cpu_render"]["p95_ns"], 100);

    for flags in ["--json --gpu-p95-ms 1", "--json --require-timestamps"] {
        let options = opts(flags);
        assert!(Recorder::new(missing, options.needs_gpu()).is_err());
        assert_eq!(
            report.status(&options, Some("missing")),
            Status::TimestampsUnavailable
        );
        assert!(report.record(&options, &sample(100, None)).is_err());
        assert_eq!(
            Report::default().status(&options, Some("device")),
            Status::Error
        );
    }
    Ok(())
}

#[test]
fn no_implicit_budget_and_no_partial_samples() -> Result<()> {
    let options = opts("--json");
    let mut report = active();
    let mut row = sample(30_000_000, Some(35_000_000));
    report.record(&options, &row)?;
    assert_eq!(report.status(&options, None), Status::Ok);
    assert!(report.violations.is_empty());
    row.measured.gpu.as_mut().unwrap().samples -= 1;
    assert!(report.record(&options, &row).is_err());
    row.measured.gpu = None;
    assert!(report.record(&options, &row).is_err());
    let mut skipped = sample(10, Some(20));
    skipped.measured.last_frame += 1;
    assert!(report.record(&options, &skipped).is_err());
    assert_eq!(report.results.len(), 1);
    Ok(())
}

#[test]
fn a_failed_query_cannot_be_reported_as_optional_or_replaced_with_cpu_time() {
    let options = opts("--json");
    let mut report = active();
    report.timestamps = Some(GpuTimingStatus::Failed(
        yuyib::render::GpuTimingError::MapFailed(31),
    ));
    assert!(report.record(&options, &sample(100, None)).is_err());
    let doc = report.document(&options, Some("map failed"));
    assert_eq!(doc["status"], "error");
    assert_eq!(doc["timestamps"]["status"], "failed");
    assert!(doc["timestamps"]["reason"].as_str().unwrap().contains("31"));
    assert_eq!(doc["results"], json!([]));
}
