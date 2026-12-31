//! Загружает процедурный GLB, разбивает его на CPU и сверяет каждый угол.

mod grid;

use std::{
    error::Error,
    time::{Duration, Instant},
};

use yuyib_gltf::{
    ImportOptions, ImportedAsset, MeshSplitLimits, MeshSplitReport, StaticMeshSplitError,
    import_scene_bytes_embedded,
};
use yuyib_model::{MeshPrimitiveRef, MeshSplitError};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let bench = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(arg), None) if arg == "--bench" => true,
        (Some(arg), None) if arg == "--help" => {
            println!("split_static [--bench]");
            return Ok(());
        }
        _ => return Err("expected split_static [--bench]".into()),
    };

    let limits = MeshSplitLimits::default();
    run(256, if bench { 7 } else { 1 }, limits)?;
    if bench {
        run(1024, 7, limits)?;
        run(
            1024,
            7,
            MeshSplitLimits {
                max_bytes_per_part: 1024 * 1024,
                ..limits
            },
        )?;
    }
    Ok(())
}

fn run(cells: u16, samples: usize, limits: MeshSplitLimits) -> Result<(), Box<dyn Error>> {
    let glb = grid::glb(cells)?;
    let options = ImportOptions::default();
    let mut source = import_scene_bytes_embedded(&glb, options)?;
    let mut imports = Vec::new();
    let mut splits = Vec::new();
    let mut duplicates = 0;
    for trial in 0..samples {
        let start = Instant::now();
        let mut asset = import_scene_bytes_embedded(&glb, options)?;
        imports.push(start.elapsed());

        let start = Instant::now();
        let report = asset.split_static_primitives(limits)?;
        splits.push(start.elapsed());
        verify(&source, &asset, &report, limits);

        if trial == 0 {
            duplicates = report.duplicate_vertices;
            let peak = report
                .parts()
                .iter()
                .map(|p| p.bytes)
                .max()
                .unwrap_or_default();
            println!(
                "GLB={} vertices={} triangles={} max_part_bytes={} parts={} duplicates={} source_bytes={} output_bytes={} largest_part={peak}",
                glb.len(),
                report.source_vertices,
                report.indices / 3,
                limits.max_bytes_per_part,
                report.parts().len(),
                report.duplicate_vertices,
                report.source_bytes,
                report.output_bytes,
            );
        } else {
            assert_eq!(report.duplicate_vertices, duplicates);
        }
    }
    println!(
        "samples={samples} median_import_ms={:.3} median_split_ms={:.3} mismatched_corners=0",
        median_ms(&mut imports),
        median_ms(&mut splits)
    );
    if samples > 1 {
        verify_rejection(&mut source, limits, duplicates, samples);
    }
    Ok(())
}

fn verify_rejection(
    asset: &mut ImportedAsset,
    limits: MeshSplitLimits,
    duplicates: usize,
    samples: usize,
) {
    let strict = MeshSplitLimits {
        max_duplicate_vertices: duplicates.checked_sub(1).expect("shared grid boundary"),
        ..limits
    };
    let original = asset.model.meshes()[0].primitives()[0].positions().as_ptr();
    let mut times = Vec::new();
    for _ in 0..samples {
        let start = Instant::now();
        let result = asset.split_static_primitives(strict);
        times.push(start.elapsed());
        assert_eq!(
            result.unwrap_err(),
            StaticMeshSplitError::Geometry(MeshSplitError::LimitExceeded {
                primitive: MeshPrimitiveRef::mesh(0),
                resource: "max_duplicate_vertices",
                required: duplicates,
                limit: strict.max_duplicate_vertices,
            })
        );
        assert_eq!(
            asset.model.meshes()[0].primitives()[0].positions().as_ptr(),
            original
        );
    }
    println!(
        "rejected_duplicate_limit={} median_reject_ms={:.3}",
        strict.max_duplicate_vertices,
        median_ms(&mut times)
    );
}

fn median_ms(times: &mut [Duration]) -> f64 {
    times.sort_unstable();
    times[times.len() / 2].as_secs_f64() * 1000.
}

fn verify(
    source: &ImportedAsset,
    asset: &ImportedAsset,
    report: &MeshSplitReport,
    limits: MeshSplitLimits,
) {
    assert_eq!(asset.scene, source.scene);
    assert_eq!(asset.report(), source.report());
    assert_eq!(asset.model.materials(), source.model.materials());
    assert_eq!(asset.model.meshes().len(), 1);
    assert_eq!(source.model.meshes()[0].primitives().len(), 1);
    let input = &source.model.meshes()[0].primitives()[0];
    let parts = asset.model.meshes()[0].primitives();
    assert!(input.positions().len() > usize::from(u16::MAX));
    assert_eq!(report.source_vertices, input.positions().len());
    assert_eq!(report.indices, input.indices().len());
    assert_eq!(
        report.source_bytes,
        report.source_vertices * 56 + report.indices * 4
    );
    assert!(report.output_bytes <= limits.max_output_bytes);
    assert!(parts.len() > 1);
    assert_eq!(
        parts.len(),
        report.parts_for(MeshPrimitiveRef::mesh(0)).len()
    );
    assert_eq!(report.removed_vertices, 0);
    assert_eq!(
        report.output_vertices,
        report.source_vertices + report.duplicate_vertices
    );
    assert_eq!(
        report.output_bytes,
        report.source_bytes + 56 * report.duplicate_vertices
    );

    let mut cursor = 0;
    for (index, output) in parts.iter().enumerate() {
        let part = report
            .part(MeshPrimitiveRef::new(0, index))
            .expect("part in report");
        assert_eq!(part.triangles.start * 3, cursor);
        assert!(output.positions().len() <= limits.max_vertices_per_part);
        assert!(output.indices().len() <= limits.max_indices_per_part);
        assert_eq!(
            part.bytes,
            output.positions().len() * 56 + output.indices().len() * 4
        );
        assert!(part.bytes <= limits.max_bytes_per_part);
        assert_eq!(output.material(), input.material());
        for &local in output.indices() {
            let src = input.indices()[cursor] as usize;
            let dst = local as usize;
            assert_eq!(input.positions()[src], output.positions()[dst]);
            assert_eq!(
                input.normals().unwrap()[src],
                output.normals().unwrap()[dst]
            );
            assert_eq!(
                input.tangents().unwrap()[src],
                output.tangents().unwrap()[dst]
            );
            for set in [0, 7] {
                assert_eq!(
                    input.tex_coords(set).unwrap()[src],
                    output.tex_coords(set).unwrap()[dst]
                );
            }
            cursor += 1;
        }
        assert_eq!(part.triangles.end * 3, cursor);
    }
    assert_eq!(cursor, input.indices().len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_glb_preserves_all_corners_and_rejects_insufficient_output() {
        let glb = grid::glb(256).unwrap();
        let mut asset = import_scene_bytes_embedded(&glb, ImportOptions::default()).unwrap();
        let original = asset.clone();
        let limits = MeshSplitLimits::default();
        assert!(matches!(
            asset.split_static_primitives(MeshSplitLimits {
                max_parts: 1,
                ..limits
            }),
            Err(StaticMeshSplitError::Geometry(
                MeshSplitError::LimitExceeded {
                    resource: "max_parts",
                    ..
                }
            ))
        ));
        assert_eq!(asset, original);
        let report = asset.split_static_primitives(limits).unwrap();
        assert_eq!(report.source_vertices, 66_049);
        assert_eq!(report.parts().len(), 2);
        assert_eq!(report.duplicate_vertices, 257);
        verify(&original, &asset, &report, limits);
    }

    #[test]
    fn byte_limit_alone_controls_each_output_buffer() {
        let glb = grid::glb(256).unwrap();
        let mut asset = import_scene_bytes_embedded(&glb, ImportOptions::default()).unwrap();
        let original = asset.clone();
        let limits = MeshSplitLimits {
            max_bytes_per_part: 1024 * 1024,
            max_vertices_per_part: usize::MAX,
            max_indices_per_part: usize::MAX,
            ..MeshSplitLimits::default()
        };
        let report = asset.split_static_primitives(limits).unwrap();
        assert!(report.parts().len() > 2);
        for part in &report.parts()[..report.parts().len() - 1] {
            assert!(limits.max_bytes_per_part - part.bytes < 3 * (56 + 4));
        }
        verify(&original, &asset, &report, limits);
    }
}
