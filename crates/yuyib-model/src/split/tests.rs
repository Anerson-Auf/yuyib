use super::*;
use crate::{Material, MaterialIndex, Mesh, ModelTexture, ModelTextureIndex, TextureBinding};

fn quad() -> MeshPrimitive {
    MeshPrimitive::new(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]],
        vec![0, 1, 2, 2, 1, 3],
    )
    .unwrap()
}

fn seams() -> MeshPrimitive {
    // Позиции 3 и 4 совпадают, но нормали и UV у них разные.
    let mut p = MeshPrimitive::new(
        [0., 1., 2., 3., 3., 5., 6.].map(|x| [x, -0.0, x]).to_vec(),
        vec![4, 1, 3, 3, 1, 2, 2, 5, 4, 4, 4, 1],
    )
    .unwrap()
    .with_normals((0..7_u8).map(|i| [f32::from(i), 0., 1.]).collect())
    .unwrap()
    .with_tangents(
        (0..7_u8)
            .map(|i| [1., f32::from(i), 0., if i & 1 == 0 { -1. } else { 1. }])
            .collect(),
    )
    .unwrap()
    .with_texture_blend_weights((0..7_u8).map(|i| f32::from(i) / 8.).collect())
    .unwrap()
    .with_material(MaterialIndex::new(1));
    for set in 0..8 {
        p = p
            .with_tex_coords(
                set,
                (0..7_u8).map(|i| [f32::from(set), f32::from(i)]).collect(),
            )
            .unwrap();
    }
    p
}

fn tight() -> MeshSplitLimits {
    MeshSplitLimits {
        max_source_vertices: 7,
        max_indices: 12,
        max_parts_per_primitive: 2,
        max_vertices_per_part: 4,
        max_indices_per_part: 6,
        max_bytes_per_part: 456,
        max_parts: 2,
        max_output_vertices: 8,
        max_duplicate_vertices: 3,
        max_output_bytes: 912,
    }
}

fn verify_corners(before: &MeshPrimitive, after: &MeshPrimitive, part: &MeshSplitPart) {
    let source = &before.indices.as_chunks::<3>().0[part.triangles.clone()];
    assert_eq!(source.len() * 3, after.indices.len());
    assert_eq!(after.positions.len(), part.vertices);
    assert_eq!(after.material(), before.material());
    after.validate().unwrap();
    for (&src, &dst) in source.as_flattened().iter().zip(&after.indices) {
        let i = src as usize;
        let j = dst as usize;
        assert_eq!(
            before.positions[i].map(f32::to_bits),
            after.positions[j].map(f32::to_bits)
        );
        assert_eq!(
            before.normals().map(|v| v[i]),
            after.normals().map(|v| v[j])
        );
        assert_eq!(
            before.tangents().map(|v| v[i]),
            after.tangents().map(|v| v[j])
        );
        assert_eq!(
            before.texture_blend_weights().map(|v| v[i]),
            after.texture_blend_weights().map(|v| v[j])
        );
        for set in 0..8 {
            assert_eq!(
                before.tex_coords(set).map(|v| v[i]),
                after.tex_coords(set).map(|v| v[j])
            );
        }
    }
}

#[test]
fn exact_budgets_keep_seams_handedness_all_uvs_and_degenerate_triangles() {
    let input = seams();
    let (parts, report) = input.split_triangles(tight()).unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].indices(), &[0, 1, 2, 2, 1, 3]);
    assert_eq!(parts[1].indices(), &[0, 1, 2, 2, 2, 3]);
    assert_eq!(report.output_vertices, 8);
    assert_eq!(report.duplicate_vertices, 3);
    assert_eq!(report.removed_vertices, 2);
    assert_eq!(report.source_bytes, 804);
    assert_eq!(report.output_bytes, 912);
    for (i, part) in report.parts().iter().enumerate() {
        assert_eq!(part.source, MeshPrimitiveRef::mesh(0));
        assert_eq!(part.output, MeshPrimitiveRef::new(0, i));
        assert_eq!(part.triangles, 2 * i..2 * i + 2);
        assert_eq!(part.bytes, 456);
        verify_corners(&input, &parts[i], part);
    }
}

#[test]
fn every_input_and_output_limit_fails_independently() {
    let input = seams();
    let base = tight();
    for (limits, resource, required) in [
        (
            MeshSplitLimits {
                max_source_vertices: 6,
                ..base
            },
            "max_source_vertices",
            7,
        ),
        (
            MeshSplitLimits {
                max_indices: 11,
                ..base
            },
            "max_indices",
            12,
        ),
        (
            MeshSplitLimits {
                max_parts_per_primitive: 1,
                ..base
            },
            "max_parts_per_primitive",
            2,
        ),
        (
            MeshSplitLimits {
                max_parts: 1,
                ..base
            },
            "max_parts",
            2,
        ),
        (
            MeshSplitLimits {
                max_output_vertices: 7,
                ..base
            },
            "max_output_vertices",
            8,
        ),
        (
            MeshSplitLimits {
                max_duplicate_vertices: 2,
                ..base
            },
            "max_duplicate_vertices",
            3,
        ),
        (
            MeshSplitLimits {
                max_output_bytes: 911,
                ..base
            },
            "max_output_bytes",
            912,
        ),
    ] {
        assert_eq!(
            input.split_triangles(limits).unwrap_err(),
            MeshSplitError::LimitExceeded {
                primitive: MeshPrimitiveRef::mesh(0),
                resource,
                required,
                limit: required - 1,
            }
        );
    }
}

#[test]
fn independent_part_limits_cut_only_between_triangles() {
    let q = quad();
    let base = MeshSplitLimits::default();
    let (unchanged, report) = q
        .split_triangles(MeshSplitLimits {
            max_bytes_per_part: 72,
            max_vertices_per_part: 4,
            max_indices_per_part: 6,
            max_duplicate_vertices: 0,
            ..base
        })
        .unwrap();
    assert_eq!(unchanged.as_slice(), std::slice::from_ref(&q));
    assert!(!report.parts()[0].remapped);
    for limits in [
        MeshSplitLimits {
            max_vertices_per_part: 3,
            ..base
        },
        MeshSplitLimits {
            max_indices_per_part: 5,
            ..base
        },
        MeshSplitLimits {
            max_bytes_per_part: 71,
            ..base
        },
        MeshSplitLimits {
            max_bytes_per_part: 48,
            ..base
        },
    ] {
        let (parts, report) = q.split_triangles(limits).unwrap();
        assert_eq!(report.output_bytes, 96);
        assert_eq!(report.duplicate_vertices, 2);
        assert_eq!(parts.len(), 2);
        for (out, part) in parts.iter().zip(report.parts()) {
            verify_corners(&q, out, part);
        }
    }
    for limits in [
        MeshSplitLimits {
            max_vertices_per_part: 2,
            ..base
        },
        MeshSplitLimits {
            max_indices_per_part: 2,
            ..base
        },
        MeshSplitLimits {
            max_bytes_per_part: 47,
            ..base
        },
    ] {
        assert_eq!(
            q.split_triangles(limits).unwrap_err(),
            MeshSplitError::TriangleTooLarge {
                primitive: MeshPrimitiveRef::mesh(0),
                triangle: 0,
                vertices: 3,
                bytes: 48,
            }
        );
    }
}

#[test]
fn sparse_single_part_compacts_only_when_oversized() {
    let input = MeshPrimitive::new(vec![[0.; 3]; 129], vec![128, 128, 128, 128, 128, 128])
        .unwrap()
        .with_tex_coords(7, (0..129_u8).map(|i| [f32::from(i), 0.]).collect())
        .unwrap();
    let (identity, original) = input.split_triangles(MeshSplitLimits::default()).unwrap();
    assert_eq!(&identity[0], &input);
    assert_eq!(original.removed_vertices, 0);
    let (parts, report) = input
        .split_triangles(MeshSplitLimits {
            max_vertices_per_part: 1,
            max_parts: 1,
            max_duplicate_vertices: 0,
            ..MeshSplitLimits::default()
        })
        .unwrap();
    assert_eq!(report.removed_vertices, 128);
    assert_eq!(report.output_vertices, 1);
    assert_eq!(report.output_bytes, 44);
    assert!(report.parts()[0].remapped);
    verify_corners(&input, &parts[0], &report.parts()[0]);
}

#[test]
fn part_and_duplicate_budgets_are_checked_even_when_every_triangle_is_identical() {
    let base = MeshSplitLimits::default();
    let single = MeshSplitLimits {
        max_indices_per_part: 3,
        ..base
    };
    let repeated = |n| MeshPrimitive::new(vec![[0.; 3]; 3], [2, 0, 1].repeat(n)).unwrap();
    let (parts, report) = repeated(base.max_parts_per_primitive)
        .split_triangles(single)
        .unwrap();
    assert_eq!(parts.len(), base.max_parts_per_primitive);
    assert_eq!(report.duplicate_vertices, 3 * (parts.len() - 1));
    assert_eq!(report.removed_vertices, 0);

    for (limits, resource, limit) in [
        (
            single,
            "max_parts_per_primitive",
            base.max_parts_per_primitive,
        ),
        (
            MeshSplitLimits {
                max_parts_per_primitive: usize::MAX,
                ..single
            },
            "max_parts",
            base.max_parts,
        ),
    ] {
        assert_eq!(
            repeated(limit + 1).split_triangles(limits).unwrap_err(),
            MeshSplitError::LimitExceeded {
                primitive: MeshPrimitiveRef::mesh(0),
                resource,
                required: limit + 1,
                limit,
            }
        );
    }
}

#[test]
fn zero_and_large_limits_never_become_allocation_sizes() {
    let limits = MeshSplitLimits {
        max_source_vertices: usize::MAX,
        max_indices: usize::MAX,
        max_parts_per_primitive: usize::MAX,
        max_vertices_per_part: usize::MAX,
        max_indices_per_part: usize::MAX,
        max_bytes_per_part: usize::MAX,
        max_parts: usize::MAX,
        max_output_vertices: usize::MAX,
        max_duplicate_vertices: 0,
        max_output_bytes: usize::MAX,
    };
    assert_eq!(quad().split_triangles(limits).unwrap().0, [quad()]);
    assert!(matches!(
        quad().split_triangles(MeshSplitLimits {
            max_parts: 0,
            ..limits
        }),
        Err(MeshSplitError::LimitExceeded {
            resource: "max_parts",
            required: 1,
            limit: 0,
            ..
        })
    ));
    let p = MeshPrimitive::new(vec![[0.; 3]; 3], vec![0, 0, 0, 0, 1, 2]).unwrap();
    assert!(matches!(
        p.split_triangles(MeshSplitLimits {
            max_vertices_per_part: 1,
            ..limits
        }),
        Err(MeshSplitError::TriangleTooLarge {
            triangle: 1,
            vertices: 3,
            ..
        })
    ));
}

fn multi() -> Model {
    let a = MeshPrimitive::new(vec![[0.; 3]; 3], vec![2, 0, 1])
        .unwrap()
        .with_material(MaterialIndex::new(0));
    Model::new(
        vec![
            Mesh::new(
                Some("section".into()),
                vec![a.clone(), quad(), a.clone(), seams()],
            )
            .unwrap(),
            Mesh::new(Some("section".into()), vec![a, quad()]).unwrap(),
        ],
        vec![
            Material::new(),
            Material::new()
                .with_name("layer")
                .with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 7)),
        ],
        vec![ModelTexture::new("layer.png")],
    )
    .unwrap()
}

#[test]
fn model_preserves_mesh_slots_and_moves_unchanged_streams_without_cloning() {
    let mut model = multi();
    let before = model.clone();
    let original = model.meshes[0].primitives[2].positions.as_ptr();
    let limits = MeshSplitLimits {
        max_indices_per_part: 3,
        ..MeshSplitLimits::default()
    };
    let report = model.split_static_primitives(limits).unwrap();
    model.validate().unwrap();
    assert_eq!(report.source_primitives, 6);
    assert_eq!(report.parts().len(), 11);
    assert_eq!(model.meshes[0].primitives[3].positions.as_ptr(), original);
    assert_eq!(model.materials, before.materials);
    assert_eq!(model.textures, before.textures);
    assert_eq!(report.parts_for(MeshPrimitiveRef::new(0, 3)).len(), 4);
    assert_eq!(report.parts_for(MeshPrimitiveRef::new(0, 4)), &[]);
    assert!(report.part(MeshPrimitiveRef::new(0, 8)).is_none());
    assert!(report.part(MeshPrimitiveRef::new(1, 3)).is_none());
    for (m, mesh) in before.meshes.iter().enumerate() {
        assert_eq!(model.meshes[m].name(), mesh.name());
        let mut next = 0;
        for (i, input) in mesh.primitives.iter().enumerate() {
            let mut start = 0;
            for part in report.parts_for(MeshPrimitiveRef::new(m, i)) {
                assert_eq!(part.source, MeshPrimitiveRef::new(m, i));
                assert_eq!(part.output, MeshPrimitiveRef::new(m, next));
                assert_eq!(report.part(part.output), Some(part));
                assert_eq!(part.triangles.start, start);
                start = part.triangles.end;
                verify_corners(input, &model.meshes[m].primitives[next], part);
                next += 1;
            }
            assert_eq!(start * 3, input.indices.len());
        }
        assert_eq!(next, model.meshes[m].primitives.len());
    }
    let split = model.clone();
    let second = model.split_static_primitives(limits).unwrap();
    assert!(
        second
            .parts()
            .iter()
            .all(|p| !p.remapped && p.source == p.output)
    );
    assert_eq!(model, split);
}

#[test]
fn restores_exact_layout_across_meshes_even_under_looser_limits() {
    let mut model = multi();
    let mut sparse = quad();
    sparse.positions.resize(25, [7.; 3]);
    model.meshes[1].primitives.push(sparse);
    let limits = MeshSplitLimits {
        max_vertices_per_part: 4,
        ..MeshSplitLimits::default()
    };
    let report = model.split_static_primitives(limits).unwrap();
    assert!(report.removed_vertices >= 21);
    assert!(report.duplicate_vertices > 0);
    assert_eq!(report.sources().len(), 7);
    assert_eq!(
        report.sources()[6],
        MeshSplitSource {
            vertices: 25,
            retained: 4,
            parts: 1
        }
    );
    let restored =
        MeshSplitReport::from_cooked_layout(&model, report.sources(), MeshSplitLimits::default())
            .unwrap();
    assert_eq!(restored, report);
    assert!(restored.parts_for(MeshPrimitiveRef::new(1, 2))[0].remapped);
    let before = model.clone();
    for tighter in [
        MeshSplitLimits {
            max_parts: report.parts().len() - 1,
            ..limits
        },
        MeshSplitLimits {
            max_parts_per_primitive: 1,
            ..limits
        },
        MeshSplitLimits {
            max_indices: report.indices - 1,
            ..limits
        },
        MeshSplitLimits {
            max_source_vertices: report.source_vertices - 1,
            ..limits
        },
        MeshSplitLimits {
            max_output_vertices: report.output_vertices - 1,
            ..limits
        },
        MeshSplitLimits {
            max_output_bytes: report.output_bytes - 1,
            ..limits
        },
        MeshSplitLimits {
            max_duplicate_vertices: report.duplicate_vertices - 1,
            ..limits
        },
        MeshSplitLimits {
            max_vertices_per_part: 3,
            ..limits
        },
        MeshSplitLimits {
            max_bytes_per_part: 100,
            ..limits
        },
        MeshSplitLimits {
            max_indices_per_part: 3,
            ..limits
        },
    ] {
        assert!(
            matches!(
                MeshSplitReport::from_cooked_layout(&model, report.sources(), tighter),
                Err(MeshSplitError::LimitExceeded { .. })
            ),
            "{tighter:?}"
        );
    }
    assert_eq!(before, model);
}

#[test]
fn refuses_missing_extra_cross_mesh_or_damaged_parts() {
    let mut model = multi();
    let limits = MeshSplitLimits {
        max_indices_per_part: 3,
        ..MeshSplitLimits::default()
    };
    let report = model.split_static_primitives(limits).unwrap();
    let sources = report.sources();
    let invalid = |model: &Model, layout: &[MeshSplitSource]| {
        assert!(matches!(
            MeshSplitReport::from_cooked_layout(model, layout, limits),
            Err(MeshSplitError::InvalidLayout { .. })
        ));
    };
    invalid(&model, &sources[1..]);
    invalid(&model, &sources[..5]);
    let mut extra = sources.to_vec();
    extra.push(sources[0]);
    invalid(&model, &extra);
    for parts in [0, 5] {
        let mut bad = sources.to_vec();
        bad[3].parts = parts;
        invalid(&model, &bad);
    }
    let mut bad = sources.to_vec();
    bad[1].retained = 2;
    invalid(&model, &bad);
    let mut bad = model.clone();
    bad.meshes[0].primitives[2].material = Some(MaterialIndex::new(0));
    invalid(&bad, sources);
    let mut bad = model.clone();
    bad.meshes[0].primitives[2].indices.swap(0, 1);
    invalid(&bad, sources);
    let mut bad = model.clone();
    bad.meshes[0].primitives[2].normals = Some(vec![[0.; 3]; 3]);
    invalid(&bad, sources);
    model.meshes[1].primitives[0].positions[2][1] = f32::NAN;
    assert!(matches!(
        MeshSplitReport::from_cooked_layout(&model, sources, limits),
        Err(MeshSplitError::NonFinite { .. })
    ));
}

#[test]
fn failure_in_last_mesh_keeps_every_input_buffer() {
    let mut model = multi();
    let before = model.clone();
    let first = model.meshes[0].primitives[1].indices.as_ptr();
    let err = model
        .split_static_primitives(MeshSplitLimits {
            max_parts: 10,
            max_indices_per_part: 3,
            ..MeshSplitLimits::default()
        })
        .unwrap_err();
    assert_eq!(
        err,
        MeshSplitError::LimitExceeded {
            primitive: MeshPrimitiveRef::new(1, 1),
            resource: "max_parts",
            required: 11,
            limit: 10,
        }
    );
    assert_eq!(model, before);
    assert_eq!(model.meshes[0].primitives[1].indices.as_ptr(), first);

    model.meshes[1].primitives[1].indices[5] = u32::MAX;
    let invalid = model.clone();
    assert!(matches!(
        model.split_static_primitives(MeshSplitLimits::default()),
        Err(MeshSplitError::InvalidPrimitive {
            error: MeshValidationError::IndexOutOfBounds { .. },
            ..
        })
    ));
    assert_eq!(model, invalid);
    model.meshes[1].primitives[1] = quad().with_material(MaterialIndex::new(2));
    assert!(matches!(
        model.split_static_primitives(MeshSplitLimits::default()),
        Err(MeshSplitError::InvalidModel(
            ModelValidationError::MissingMaterial {
                mesh_index: 1,
                primitive_index: 1,
                ..
            }
        ))
    ));
    model.meshes[1].primitives.clear();
    assert_eq!(
        model.split_static_primitives(MeshSplitLimits::default()),
        Err(MeshSplitError::EmptyMesh(1))
    );
    assert!(matches!(
        Model::default().split_static_primitives(MeshSplitLimits::default()),
        Err(MeshSplitError::InvalidModel(
            ModelValidationError::EmptyModel
        ))
    ));
}

#[test]
fn invalid_streams_fail_even_without_splitting() {
    let mut bad = seams();
    bad.tex_coords[7].as_mut().unwrap()[2][0] = f32::INFINITY;
    assert_eq!(
        bad.split_triangles(MeshSplitLimits::default()).unwrap_err(),
        MeshSplitError::NonFinite {
            primitive: MeshPrimitiveRef::mesh(0),
            attribute: Some(AttributeKind::TexCoords(7)),
            vertex: 2,
        }
    );
    bad.tex_coords[7] = None;
    bad.texture_blend_weights.as_mut().unwrap().pop();
    assert!(matches!(
        bad.split_triangles(MeshSplitLimits::default()),
        Err(MeshSplitError::InvalidPrimitive {
            error: MeshValidationError::AttributeCountMismatch {
                attribute: AttributeKind::TextureBlendWeights,
                ..
            },
            ..
        })
    ));
    let mut bad = quad();
    bad.positions[3][2] = f32::NAN;
    assert!(matches!(
        bad.split_triangles(MeshSplitLimits::default()),
        Err(MeshSplitError::NonFinite {
            attribute: None,
            vertex: 3,
            ..
        })
    ));
}

#[test]
fn u32_source_indices_cross_the_16_bit_boundary_without_truncation() {
    let positions = (0..65_538_u32)
        .map(|i| [f32::from_bits(0x3f80_0000 + i), 0., 0.])
        .collect();
    let mut indices: Vec<_> = (0..65_538).collect();
    indices.swap(0, 65_537);
    let source = MeshPrimitive::new(positions, indices).unwrap();
    let (parts, report) = source.split_triangles(MeshSplitLimits::default()).unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].positions.len(), 65_535);
    assert_eq!(parts[1].positions.len(), 3);
    for (out, part) in parts.iter().zip(report.parts()) {
        verify_corners(&source, out, part);
    }
}

#[test]
fn every_range_is_maximal_across_word_boundaries_and_shared_vertices() {
    let mut state = 239_u32;
    let mut indices: Vec<_> = (0..3 * 509)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state % 131
        })
        .collect();
    indices[..9].copy_from_slice(&[0, 63, 64, 64, 127, 128, 128, 128, 128]);
    let input = MeshPrimitive::new(
        (0..131_u8).map(|x| [f32::from(x), 0., 1.]).collect(),
        indices,
    )
    .unwrap();
    for max_vertices_per_part in [3, 4, 17, 64, 131] {
        let limits = MeshSplitLimits {
            max_vertices_per_part,
            max_indices_per_part: 147,
            max_bytes_per_part: 1050,
            ..MeshSplitLimits::default()
        };
        let (output, report) = input.split_triangles(limits).unwrap();
        let triangles = input.indices.as_chunks::<3>().0;
        let mut seen = std::collections::BTreeSet::new();
        let mut end = 0;
        for (p, part) in output.iter().zip(report.parts()) {
            assert_eq!(part.triangles.start, end);
            end = part.triangles.end;
            verify_corners(&input, p, part);
            let mut used: std::collections::BTreeSet<_> = triangles[part.triangles.clone()]
                .as_flattened()
                .iter()
                .copied()
                .collect();
            seen.extend(used.iter().copied());
            assert_eq!(used.len(), part.vertices);
            assert!(
                part.vertices <= limits.max_vertices_per_part
                    && part.bytes <= limits.max_bytes_per_part
            );
            assert!(p.indices.len() <= limits.max_indices_per_part);
            if let Some(next) = triangles.get(end) {
                used.extend(next);
                let count = p.indices.len() + 3;
                assert!(
                    count > limits.max_indices_per_part
                        || used.len() > max_vertices_per_part
                        || 12 * used.len() + 4 * count > limits.max_bytes_per_part
                );
            }
        }
        assert_eq!(end, triangles.len());
        assert_eq!(
            report.output_vertices - report.duplicate_vertices,
            seen.len()
        );
        assert_eq!(report.removed_vertices, 131 - seen.len());
    }
}
