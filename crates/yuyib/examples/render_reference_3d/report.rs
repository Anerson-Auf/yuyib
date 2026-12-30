use std::{
    io::{self, Write},
    process::ExitCode,
    time::Duration,
};

use serde::Serialize;
use serde_json::{Value, json};
use yuyib::render::{FrameTimePercentiles, GpuTimingStatus, wgpu::AdapterInfo};

use super::{
    FULL, Result, Shot,
    measure::{FRAMES, Measurements, READBACKS, WARMUP},
    options::Options,
    visual::{Control, Grid},
};

const SCHEMA: &str = "yuyib.render_reference_3d.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
enum Status {
    Ok = 0,
    Error = 1,
    InvalidArguments = 2,
    BudgetExceeded = 3,
    TimestampsUnavailable = 4,
}

#[derive(Serialize)]
struct Violation {
    scene: Shot,
    run: u8,
    metric: &'static str,
    actual_ns: u128,
    limit_ns: u64,
}

pub(super) struct Sample {
    pub scene: Shot,
    pub run: u8,
    pub measured: Measurements,
    pub grids: Vec<Grid>,
    pub controls: Vec<Control>,
}

#[derive(Default)]
pub(super) struct Report {
    adapter: Option<Value>,
    pub(super) timestamps: Option<GpuTimingStatus>,
    results: Vec<Value>,
    violations: Vec<Violation>,
}

fn series(p: FrameTimePercentiles) -> Result<Value> {
    Ok(json!({
        "n": p.samples,
        "p50_ns": u64::try_from(p.p50.as_nanos())?,
        "p95_ns": u64::try_from(p.p95.as_nanos())?,
        "p99_ns": u64::try_from(p.p99.as_nanos())?,
    }))
}

fn print_times(label: &str, p: FrameTimePercentiles) {
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "  {label:<18} n={:<3}  median {:.4} ms  p95 {:.4} ms  p99 {:.4} ms",
        p.samples,
        ms(p.p50),
        ms(p.p95),
        ms(p.p99)
    );
}

impl Sample {
    fn print(&self) {
        let m = &self.measured;
        println!(
            "  моделей {}  треугольников {}  вызовов {}  проходов {}",
            m.draw.model_instances, m.draw.triangles, m.draw.draw_calls, m.draw.render_passes
        );
        if let Some(p) = m.gpu {
            print_times("GPU timestamps", p);
        } else {
            println!("  GPU timestamps     n=0  аппаратные метки недоступны");
        }
        print_times("CPU render_frame", m.cpu);
        print_times("CPU capture_rgba8", m.readback);
        for grid in &self.grids {
            println!(
                "  {} × {}  ошибка RGB по сетке, средняя {:.3}, максимум {}",
                grid.size[0], grid.size[1], grid.mean_rgb_error, grid.max_rgb_error
            );
        }
        println!("  Возврат к 1920 × 1080 с точным совпадением RGBA8");
        for control in &self.controls {
            println!(
                "  {:?} отклонён, {}  эталон {:?}, получено {:?}",
                control.shot, control.region, control.reference, control.observed
            );
        }
    }

    fn json(&self) -> Result<Value> {
        let m = &self.measured;
        Ok(json!({
            "scene": self.scene,
            "run": self.run,
            "first_frame": m.first_frame,
            "last_frame": m.last_frame,
            "draw": {
                "models": m.draw.model_instances, "triangles": m.draw.triangles,
                "draw_calls": m.draw.draw_calls, "render_passes": m.draw.render_passes,
            },
            "cpu_render": series(m.cpu)?,
            "gpu": m.gpu.map(series).transpose()?,
            "cpu_readback": series(m.readback)?,
            "grids": self.grids,
            "resize_exact": true,
            "negative_controls": self.controls,
        }))
    }
}

fn timing_json(status: GpuTimingStatus) -> Value {
    match status {
        GpuTimingStatus::Active { period_ns, mode } => json!({
            "status": "active", "period_ns": period_ns, "mode": format!("{mode:?}"),
        }),
        GpuTimingStatus::Unavailable(reason) => json!({
            "status": "unavailable", "reason": format!("{reason:?}"),
        }),
        GpuTimingStatus::Failed(error) => json!({"status": "failed", "reason": error.to_string()}),
        GpuTimingStatus::Disabled => json!({"status": "disabled"}),
    }
}

impl Report {
    pub fn start(&mut self, info: &AdapterInfo, status: GpuTimingStatus, opts: &Options) {
        self.timestamps = Some(status);
        self.adapter = Some(json!({
            "name": info.name, "backend": format!("{:?}", info.backend),
            "device_type": format!("{:?}", info.device_type),
            "driver": info.driver, "driver_info": info.driver_info,
            "vendor_id": info.vendor, "device_id": info.device,
        }));
        if !opts.json {
            println!(
                "{}  {:?}  {:?}  {} × {}",
                info.name, info.backend, info.device_type, FULL[0], FULL[1]
            );
            println!("Драйвер {} {}  {status:?}", info.driver, info.driver_info);
            for (name, budget) in [
                ("CPU render_frame", opts.budgets.cpu_p95_ns),
                ("GPU timestamps", opts.budgets.gpu_p95_ns),
            ] {
                if let Some(ns) = budget {
                    println!("Бюджет {name} p95 {ns} нс");
                }
            }
        }
    }

    pub fn record(&mut self, opts: &Options, sample: &Sample) -> Result<()> {
        let m = &sample.measured;
        let gpu_complete = match (self.timestamps, m.gpu) {
            (Some(GpuTimingStatus::Active { .. }), Some(p)) => p.samples == FRAMES,
            (Some(GpuTimingStatus::Unavailable(_)), None) => !opts.needs_gpu(),
            _ => false,
        };
        if m.cpu.samples != FRAMES
            || m.readback.samples != READBACKS
            || m.last_frame.checked_sub(m.first_frame) != Some(FRAMES as u64 - 1)
            || !gpu_complete
        {
            return Err("Неполная выборка для проверки времени кадра".into());
        }
        self.results.push(sample.json()?);
        if !opts.json {
            sample.print();
        }
        for (metric, measured, budget) in [
            ("cpu_render", Some(m.cpu), opts.budgets.cpu_p95_ns),
            ("gpu", m.gpu, opts.budgets.gpu_p95_ns),
        ] {
            if let (Some(time), Some(limit_ns)) = (measured, budget)
                && time.p95 > Duration::from_nanos(limit_ns)
            {
                self.violations.push(Violation {
                    scene: sample.scene,
                    run: sample.run,
                    metric,
                    limit_ns,
                    actual_ns: time.p95.as_nanos(),
                });
            }
        }
        Ok(())
    }

    fn status(&self, opts: &Options, error: Option<&str>) -> Status {
        if opts.needs_gpu() && matches!(self.timestamps, Some(GpuTimingStatus::Unavailable(_))) {
            Status::TimestampsUnavailable
        } else if error.is_some() || matches!(self.timestamps, Some(GpuTimingStatus::Failed(_))) {
            Status::Error
        } else if self.violations.is_empty() {
            Status::Ok
        } else {
            Status::BudgetExceeded
        }
    }

    pub(super) fn document(&self, opts: &Options, error: Option<&str>) -> Value {
        json!({
            "schema": SCHEMA, "status": self.status(opts, error), "error": error,
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "debug_assertions": cfg!(debug_assertions),
            "adapter": self.adapter, "timestamps": self.timestamps.map(timing_json),
            "size": FULL, "warmup": WARMUP, "frames": FRAMES, "readbacks": READBACKS,
            "runs": opts.runs(), "require_timestamps": opts.needs_gpu(),
            "budgets": opts.budgets, "violations": self.violations, "results": self.results,
        })
    }

    pub fn finish(&self, opts: &Options, result: Result<()>) -> ExitCode {
        let error = result.err().map(|e| e.to_string());
        let status = self.status(opts, error.as_deref());
        if opts.json {
            return write_json(status, &self.document(opts, error.as_deref()));
        }
        if let Some(reason) = error {
            eprintln!("{reason}");
        }
        for v in &self.violations {
            eprintln!(
                "{:?}, прогон {}, {} p95 {} нс превышает бюджет {} нс",
                v.scene, v.run, v.metric, v.actual_ns, v.limit_ns
            );
        }
        if status == Status::Ok {
            println!("Все три сцены прошли проверку.");
        }
        ExitCode::from(status as u8)
    }
}

pub(super) fn invalid_arguments(error: &str, json: bool) -> ExitCode {
    let status = Status::InvalidArguments;
    if json {
        write_json(
            status,
            &json!({"schema": SCHEMA, "status": status, "error": error}),
        )
    } else {
        eprintln!("{error}");
        ExitCode::from(status as u8)
    }
}

fn write_json(status: Status, document: &Value) -> ExitCode {
    let mut out = io::stdout().lock();
    if let Err(e) = writeln!(out, "{document}").and_then(|()| out.flush()) {
        eprintln!("Не удалось записать JSON. {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::from(status as u8)
}

#[cfg(test)]
mod tests;
