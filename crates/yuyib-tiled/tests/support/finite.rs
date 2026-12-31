//! Two equivalent finite documents with shared source dependencies.

use yuyib_assets::ImportSource;

macro_rules! file {
    ($name:literal) => {
        ImportSource::new(
            $name,
            include_bytes!(concat!("../fixtures/chunk-atlases/", $name)),
        )
    };
}

pub fn maps() -> [ImportSource<'static>; 2] {
    [file!("finite.tmx"), file!("finite.tmj")]
}

pub fn inputs() -> [ImportSource<'static>; 4] {
    [
        file!("horizontal.tsx"),
        file!("vertical.tsj"),
        file!("wide.png"),
        file!("tall.png"),
    ]
}
