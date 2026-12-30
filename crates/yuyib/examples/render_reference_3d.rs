//! Offscreen PBR regression and hardware frame timings. See `render_reference_3d/README.md`.

#[cfg(feature = "three-d")]
#[path = "render_reference_3d/mod.rs"]
mod reference;

#[cfg(feature = "three-d")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    reference::run()
}

#[cfg(not(feature = "three-d"))]
fn main() -> Result<(), &'static str> {
    Err("Для render_reference_3d включите --features profile-3d")
}
