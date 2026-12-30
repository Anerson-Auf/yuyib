//! Draw the same four-connected path in both cameras. Coordinates are tile indices.
use super::Result;
use std::ffi::OsString;
use yuyib::game_2d::{TileCollision2d, TileNavGrid2d};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Query {
    pub start: [u32; 2],
    pub goal: [u32; 2],
}

impl Query {
    pub fn parse(args: &mut impl Iterator<Item = OsString>) -> Result<Self> {
        let mut cell = || -> Result<[u32; 2]> {
            let error = "expected a pair of zero-based tile coordinates x,y";
            let argument = args.next().ok_or(error)?;
            let (x, y) = argument
                .to_str()
                .and_then(|v| v.split_once(','))
                .ok_or(error)?;
            if !x.bytes().chain(y.bytes()).all(|b| b.is_ascii_digit()) {
                return Err(error.into());
            }
            Ok([x.parse()?, y.parse()?])
        };
        Ok(Self {
            start: cell()?,
            goal: cell()?,
        })
    }

    pub fn plan(self, nav: &TileNavGrid2d, budget: usize) -> Result<Vec<Strip>> {
        let path = nav
            .find_path(self.start, self.goal)
            .ok_or("route blocked or outside map")?;
        strips(&path, budget)
    }
}

pub(super) fn navigation(
    grid: [u32; 2],
    walls: &[bool],
    floor: Option<&[bool]>,
) -> Result<TileNavGrid2d> {
    let mut solid = walls.to_vec();
    if let Some(floor) = floor {
        for (blocked, occupied) in solid.iter_mut().zip(floor) {
            *blocked |= !occupied;
        }
    }
    let collision = TileCollision2d::new(grid, solid)?;
    Ok(TileNavGrid2d::from_collision(grid, &collision)?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Path,
    Exit,
    Arrival,
}

/// A box on the 3D floor and a flat sprite share one footprint. Adjacent runs
/// overlap by half their thickness on each side so corners remain closed.
pub(super) struct Strip {
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub mark: Mark,
}

impl Strip {
    pub fn portal(cell: [u32; 2], exit: bool) -> Self {
        Self {
            center: cell.map(|v| v as f32 + 0.5),
            size: [0.76; 2],
            mark: if exit { Mark::Exit } else { Mark::Arrival },
        }
    }
}

pub(super) fn strips(path: &[[u32; 2]], budget: usize) -> Result<Vec<Strip>> {
    let (&start, &goal) = path.first().zip(path.last()).ok_or("empty path")?;
    let limit = "route exceeds the shared model budget";
    if budget == 0 {
        return Err(limit.into());
    }
    let center = |p: [u32; 2]| p.map(|x| x as f32 + 0.5);
    let pin = |p| Strip {
        center: center(p),
        size: [0.97; 2],
        mark: Mark::Path,
    };
    let mut result = vec![pin(start)];
    if start == goal {
        return Ok(result);
    }
    let mut a = center(start);
    let turns = path
        .windows(3)
        .filter_map(|w| (w[0][0] != w[2][0] && w[0][1] != w[2][1]).then_some(w[1]));
    for b in turns.chain([goal]).map(center) {
        if result.len() + 2 > budget {
            return Err(limit.into());
        }
        result.push(Strip {
            center: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
            mark: Mark::Path,
            size: [(b[0] - a[0]).abs() + 0.24, (b[1] - a[1]).abs() + 0.24],
        });
        a = b;
    }
    result.push(pin(goal));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_are_unsigned_complete_and_bounded_by_the_grid_at_query_time() {
        let parse = |args: &[&str]| Query::parse(&mut args.iter().map(OsString::from));
        assert_eq!(
            parse(&["3,14", "22,14"]).unwrap(),
            Query {
                start: [3, 14],
                goal: [22, 14]
            }
        );
        for bad in ["-1,2", "+2,1", "3,1,7", "1,", "1", "3, 5", "4294967296,1"] {
            assert!(parse(&[bad, "0,0"]).is_err());
        }
        assert!(parse(&["0,0"]).is_err());
    }

    #[test]
    fn missing_floor_cells_cut_the_path_and_misaligned_floors_are_rejected() -> Result<()> {
        use yuyib::{assets::ImportSource, tiled::TiledMapImporter};
        let query = Query {
            start: [0, 1],
            goal: [2, 1],
        };
        let plan = |name: &str, options: &str, middle: &str| -> Result<Vec<Strip>> {
            let xml = format!(
                r#"<map version="1.10" orientation="orthogonal" width="3" height="3" tilewidth="32" tileheight="32" infinite="0">
              <tileset firstgid="1" name="tiles" tilewidth="32" tileheight="32" tilecount="1" columns="1">
                <image source="tile.png" width="32" height="32"/>
              </tileset>
              <layer id="1" name="{name}" width="3" height="3" {options}>
                <data encoding="csv">1,0,1,1,{middle},1,1,0,1</data>
              </layer>
            </map>"#
            );
            let map = TiledMapImporter::default()
                .import_map(ImportSource::new("probe.tmx", xml.as_bytes()))?
                .asset;
            let floor = super::super::floor::coverage(&map, true)?;
            let nav = navigation(map.grid(), map.solid(), floor.as_deref())?;
            query.plan(&nav, 3)
        };
        assert_eq!(plan("floor", "", "1")?.len(), 3);
        assert_eq!(plan("decoration", "", "0")?.len(), 3);
        assert!(plan("floor", "", "0").is_err());
        assert!(plan("floor", r#"offsety="4""#, "1").is_err());
        assert!(plan("floor", r#"parallaxx="0.5""#, "1").is_err());
        Ok(())
    }

    #[test]
    fn straight_runs_share_draws_and_reserve_both_ends() -> Result<()> {
        let path = [[3, 1], [2, 1], [1, 1], [1, 2], [1, 3], [2, 3]];
        let spans = strips(&path, 5)?;
        assert_eq!(spans.len(), 5);
        assert_eq!(spans[1].center, [2.5, 1.5]);
        assert_eq!(spans[2].center, [1.5, 2.5]);
        assert_eq!(spans[3].center, [2.0, 3.5]);
        assert!(spans[1].size[0] > 2. && spans[1].size[1] < 0.25);
        assert!(strips(&path, 4).is_err());
        assert_eq!(strips(&path[..1], 1)?.len(), 1);
        assert!(strips(&path[..1], 0).is_err());
        Ok(())
    }
}
