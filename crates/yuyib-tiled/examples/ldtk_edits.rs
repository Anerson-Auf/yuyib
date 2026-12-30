//! Два запуска с одним миром и отдельным сохранением. См. `cook::world::stream`.
#[path = "support/ldtk_stream.rs"]
mod demo;

use demo::{Host, LOWER, Result, UPPER};
use std::{env, fs::File, path::PathBuf};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, write_ypack};
use yuyib_game_2d::TileFlip2d;
use yuyib_tiled::cook::world::stream::{
    LdtkAutosave, LdtkWorldEdits, LdtkWorldReader, LdtkWorldStream, LevelEdit, Recovery,
    WorldEditLimits, WorldStreamLimits,
};

fn show(
    stream: &mut LdtkWorldStream<File>,
    edits: &LdtkWorldEdits,
    textures: &Assets<Texture>,
    host: &mut Host,
    iids: &[&str],
) -> Result<()> {
    let request = stream.request_with_edits(iids, edits)?;
    demo::wait(stream, textures, host, request)?;
    verify(stream, edits, iids)
}

fn verify(stream: &LdtkWorldStream<File>, edits: &LdtkWorldEdits, iids: &[&str]) -> Result<()> {
    let Some(&iid) = iids.first() else {
        if stream.active().is_some() || stream.stats().resident_bytes != 0 {
            return Err("unload retained a floor or PNG".into());
        }
        return Ok(());
    };
    let active = stream.active().ok_or("missing loaded floor")?;
    let level = active.levels.active().ok_or("inactive floor")?;
    let path = active
        .navigation(iid)?
        .find_path([0, 0], [3, 0])
        .ok_or("no path")?;
    let changed = !edits.is_empty() && iid == LOWER;
    if level.id != iid || path.len() != if iid == UPPER || changed { 4 } else { 8 } {
        return Err("unexpected floor or route".into());
    }
    if changed
        && (level.cell([0, 0]).ok_or("missing tile")?.tile != Some(0)
            || level.map.flips()[0] != TileFlip2d::from_tiled_gid_flags(0x6000_0000)
            || level.cell([3, 2]).ok_or("missing corner")?.tile.is_some())
    {
        return Err("tile edits did not persist".into());
    }
    println!(
        "{} path={} edits={} png_reads={}",
        level.name,
        path.len(),
        edits.len(),
        stream.stats().atlas_reads
    );
    Ok(())
}

fn commands() -> [LevelEdit; 4] {
    [
        LevelEdit::Paint {
            layer: 0,
            cell: [0, 0],
            region: 0,
            flip: TileFlip2d::from_tiled_gid_flags(0x6000_0000),
        },
        LevelEdit::Erase {
            layer: 0,
            cell: [3, 2],
        },
        LevelEdit::Solid {
            cell: [1, 0],
            solid: false,
        },
        LevelEdit::Solid {
            cell: [2, 0],
            solid: false,
        },
    ]
}

fn autosave(
    mut session: LdtkAutosave<File>,
    textures: &Assets<Texture>,
    host: &mut Host,
    resume: bool,
) -> Result<()> {
    let fresh = session.recovery() == Recovery::New;
    if fresh == resume {
        return Err("use auto for a new profile and resume for an existing profile".into());
    }
    for (step, ids) in [&[LOWER][..], &[UPPER], &[LOWER], &[]]
        .into_iter()
        .enumerate()
    {
        let mut ticket = Some(session.request(ids)?);
        while !session.is_idle() {
            let mut event = None;
            let ready = session.poll(textures, |job| demo::submit(host, &mut event, job))?;
            if let Some(wait) = event {
                wait.recv()?;
            }
            if ready.is_some() && ticket.take() != ready {
                return Err("wrong autosave ticket".into());
            }
        }
        if ticket.is_some() {
            return Err("missing autosave transition".into());
        }
        verify(session.stream(), session.edits(), ids)?;
        if fresh && step == 0 {
            session.apply_batch(LOWER, &commands())?;
        }
        if session.edits().len() != 4 || (step != 0 && session.is_dirty()) {
            return Err("unexpected autosave state".into());
        }
    }
    let stats = session.stream().stats();
    if stats.atlas_reads != 2 {
        return Err("unexpected PNG reload".into());
    }
    println!(
        "recovery={:?} edits={} peak={} resident={}",
        session.recovery(),
        session.edits().len(),
        stats.peak_bytes,
        stats.resident_bytes
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let (Some(action), Some(world), Some(save), None) =
        (args.next(), args.next(), args.next(), args.next())
    else {
        return Err(
            "usage: ldtk_edits save|load|auto|resume atlas-floors.ypack file-or-profile".into(),
        );
    };
    let save = PathBuf::from(save);
    let mut reader = LdtkWorldReader::open(File::open(world)?)?;
    let limits = WorldEditLimits {
        max_edits: 32,
        max_batch: 8,
    };
    let mut textures = Assets::new();
    let mut handles = Vec::new();
    for info in reader.atlases() {
        let [w, h] = info.image_pixel_size;
        handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
    }
    let budget = WorldStreamLimits {
        max_bytes: 32 * 1024,
        max_idle_atlas_bytes: 1024,
    };
    #[expect(
        clippy::default_trait_access,
        reason = "TaskPoolConfig belongs to the host"
    )]
    let mut host = Host::new(Default::default())?;
    if action == "auto" || action == "resume" {
        let session = reader.into_autosave(&textures, &handles, [1.; 2], budget, limits, &save)?;
        return autosave(session, &textures, &mut host, action == "resume");
    }
    let restored = if action == "load" {
        Some(reader.read_edits(File::open(&save)?, limits)?)
    } else if action == "save" && !save.try_exists()? {
        None
    } else {
        return Err("use load or save to a new file".into());
    };
    let mut stream = reader.into_stream(&textures, &handles, [1.; 2], budget)?;
    let mut edits = if let Some(edits) = restored {
        edits
    } else {
        let mut edits = stream.edits(limits)?;
        show(&mut stream, &edits, &textures, &mut host, &[LOWER])?;
        edits.apply_batch(&stream, LOWER, &commands())?;
        edits
    };
    if edits.len() != 4 {
        return Err("expected four saved edits".into());
    }
    for iid in [LOWER, UPPER, LOWER] {
        show(&mut stream, &edits, &textures, &mut host, &[iid])?;
    }
    show(&mut stream, &edits, &textures, &mut host, &[])?;
    let stats = stream.stats();
    if stats.atlas_reads != 2 {
        return Err("unexpected PNG reload".into());
    }
    if action == "save" {
        write_ypack(&save, &[edits.entry()])?;
    }
    println!(
        "save_bytes={} peak={} resident={}",
        save.metadata()?.len(),
        stats.peak_bytes,
        stats.resident_bytes
    );
    edits.clear();
    show(&mut stream, &edits, &textures, &mut host, &[LOWER])?;
    show(&mut stream, &edits, &textures, &mut host, &[])
}
