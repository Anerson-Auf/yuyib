//! Each import must fail independently when building the reader alone.
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::TiledMapImporter;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::LdtkProjectImporter;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::ExternalTilesetBytes;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::ExternalLdtkLevelBytes;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::TiledMapStream;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::cook::cook_map;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::cook::cook_map_cached;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::cook::atlas::cook_atlas_pack;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::cook::atlas::cook_atlases_pack;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::cook::world::cook_ldtk_world;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::cook::world::cook_ldtk_world_with_atlases;
//! ```
//!
//! ```compile_fail,E0432
//! use yuyib_tiled::cook::chunks::cook_chunk_pack;
//! ```
