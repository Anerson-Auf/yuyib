use std::{fs::File, io::Write, path::Path, time::Instant};

use yuyib_gltf::{MeshSplitLimits, StaticSceneCookConfig};
use yuyib_model::{MeshPrimitiveRef, ModelMaterialPolicy};
use yuyib_profile_3d::Game3dProfileConfig;
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::Game3dShading;

use super::{CELLS, Capture, LIMIT, Result, TRIANGLES, VERTICES, capture, grid};

#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub shading: Game3dShading,
    pub material: &'static str,
    filename: &'static str,
}

pub(super) const GRIDS: [Grid; 2] = [
    Grid {
        shading: Game3dShading::Lambert,
        material: "surface",
        filename: "lambert.y3sp",
    },
    Grid {
        shading: Game3dShading::Pbr,
        material: "paint",
        filename: "mask.y3sp",
    },
];

pub(super) fn limits() -> MeshSplitLimits {
    MeshSplitLimits {
        max_bytes_per_part: LIMIT,
        ..MeshSplitLimits::default()
    }
}

impl Grid {
    pub fn source(self) -> Result<Vec<u8>> {
        if self.shading == Game3dShading::Lambert {
            return Ok(grid::glb(CELLS)?);
        }
        let pixels = [
            [230, 15, 20, 255],
            [15, 195, 40, 255],
            [30, 50, 220, 255],
            [255, 255, 255, 0],
        ];
        let png = yuyib_image::encode_png_rgba8(2, 2, pixels.as_flattened())?;
        Ok(grid::glb_with_texture(CELLS, &png)?)
    }

    pub fn policy(self) -> ModelMaterialPolicy {
        ModelMaterialPolicy::new().remap_to_named([MeshPrimitiveRef::mesh(0)], self.material)
    }

    pub fn build(self, root: &Path, source: &[u8]) -> Result {
        let config = StaticSceneCookConfig {
            split: limits(),
            ..StaticSceneCookConfig::default()
        };
        let start = Instant::now();
        let data = config.cook(source, Some(&self.policy()))?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let mut file = File::create_new(root.join(self.filename))?;
        file.write_all(&data)?;
        file.sync_all()?;
        println!(
            "{:?} source_bytes={} artifact_bytes={} cook_ms={elapsed:.2}",
            self.shading,
            source.len(),
            data.len()
        );
        Ok(())
    }

    pub fn load(
        self,
        gpu: &mut OffscreenRenderer,
        root: &Path,
        config: Game3dProfileConfig,
    ) -> Result<Capture> {
        let path = root.join(self.filename);
        let frame = capture(
            gpu,
            &path,
            config.with_static_mesh_split(limits()),
            "cooked",
        )?;
        let report = frame.report.as_ref().ok_or("missing cooked layout")?;
        assert_eq!(report.source_vertices, VERTICES);
        assert_eq!(report.parts_for(MeshPrimitiveRef::mesh(0)).len(), 6);
        assert_eq!(report.parts().last().unwrap().triangles.end, TRIANGLES);
        println!(
            "{:?} prebuilt_parts={} rays={} bounds=equal",
            self.shading,
            report.parts().len(),
            frame.hits.len()
        );
        Ok(frame)
    }
}
