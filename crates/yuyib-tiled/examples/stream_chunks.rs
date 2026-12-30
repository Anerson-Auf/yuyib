//! Камера над готовым пакетом. Отдельный читатель сверяет результат каждого окна.

use std::{
    convert::Infallible,
    env,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver},
    },
    time::Instant,
};
use yuyib_assets::AssetLoader;
use yuyib_tiled::{
    TiledRegion,
    cook::chunks::{
        ChunkAtlasSet, ChunkMap, MAX_WINDOW_SIDE,
        stream::{ChunkDelivery, ChunkStream},
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Host = AssetLoader<(), Infallible>;

struct Meter {
    file: File,
    bytes: Arc<AtomicUsize>,
}

impl Read for Meter {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buf)?;
        self.bytes.fetch_add(count, Ordering::Relaxed);
        Ok(count)
    }
}

impl Seek for Meter {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

// В оконном приложении достаточно одного poll за кадр. Консольный пример
// просыпается по завершении задачи, пока приложение не рисует кадры.
fn tick(
    stream: &mut ChunkStream<Meter>,
    host: &mut Host,
) -> Result<(Option<ChunkDelivery>, Receiver<()>)> {
    let (wake, event) = mpsc::sync_channel(1);
    let frame = stream.poll(|job| {
        host.try_load("camera", move |_| {
            job();
            let _ = wake.try_send(());
            Ok(())
        })
        .map(drop)
    })?;
    Ok((frame, event))
}

fn show(
    stream: &mut ChunkStream<Meter>,
    host: &mut Host,
    reference: &mut ChunkMap<File>,
    bytes: &AtomicUsize,
) -> Result<()> {
    let expected = stream.pending().ok_or("no camera request")?;
    let start = Instant::now();
    let delivery = loop {
        let (ready, event) = tick(stream, host)?;
        if let Some(delivery) = ready {
            break delivery;
        }
        event.recv()?;
    };
    let elapsed = start.elapsed();
    let actual = bytes.swap(0, Ordering::Relaxed);
    let frame = delivery.frame;
    let sync = reference.load(expected.region)?;
    if delivery.request != expected || frame.map != sync.map || actual < frame.stats.read_bytes {
        return Err("wrong camera, map or physical byte count".into());
    }
    println!(
        "origin={:?} grid={:?} solid={} elapsed={elapsed:?} physical={actual} {:?}",
        frame.map.tile_origin(),
        frame.map.grid(),
        frame.map.solid().iter().filter(|&&b| b).count(),
        frame.stats,
    );
    Ok(())
}

fn arguments() -> Result<(PathBuf, TiledRegion)> {
    let mut args = env::args_os().skip(1);
    let path = args.next().map_or_else(
        || PathBuf::from("target/map-delivery/chunks.ypack"),
        PathBuf::from,
    );
    let region = if let Some(side) = args.next() {
        let side: u32 = side.to_str().ok_or("expected numeric side")?.parse()?;
        if !(2..=MAX_WINDOW_SIDE).contains(&side) || args.next().is_some() {
            return Err("usage: stream_chunks [file [side in 2..=1024]]".into());
        }
        TiledRegion::new([-i32::try_from(side / 2)?; 2], [side; 2])
    } else {
        TiledRegion::new([-2, -1], [3, 1])
    };
    Ok((path, region))
}

fn main() -> Result<()> {
    let (path, view) = arguments()?;
    let bytes = Arc::new(AtomicUsize::new(0));
    let map = ChunkMap::open(Meter {
        file: File::open(&path)?,
        bytes: Arc::clone(&bytes),
    })?;
    let tile = map.tile_pixel_size().map(f64::from);
    println!(
        "chunks={} metadata={}",
        map.chunk_count(),
        bytes.swap(0, Ordering::Relaxed)
    );
    let mut stream = map.into_stream();
    let mut reference = ChunkMap::open(File::open(path)?)?;
    // Второй читатель нужен только для сверки с синхронным API.
    let atlases = stream.take_atlases();
    if reference.take_atlases() != atlases {
        return Err("stream and reference atlases disagree".into());
    }
    for image in atlases.iter().flat_map(ChunkAtlasSet::images) {
        println!(
            "png_bytes={} pixels={:?}",
            image.png.len(),
            image.image_pixel_size
        );
    }
    #[expect(
        clippy::default_trait_access,
        reason = "TaskPoolConfig belongs to the host crate"
    )]
    let mut host = Host::new(Default::default())?;

    let [width, height] = view.size;
    stream.request(TiledRegion::new(view.origin, [width.div_ceil(2), height]))?;
    show(&mut stream, &mut host, &mut reference, &bytes)?;

    // Первое задание уже в пуле. Камера успевает сменить цель до опроса результата.
    let first = std::array::from_fn(|i| (f64::from(view.origin[i]) + 0.5) * tile[i]);
    stream.update_camera(first, tile, tile)?;
    let (stale, event) = tick(&mut stream, &mut host)?;
    if stale.is_some() {
        return Err("unexpected early delivery".into());
    }
    let extent = std::array::from_fn(|i| f64::from(view.size[i]) * tile[i]);
    let [cx, cy] = std::array::from_fn(|i| f64::from(view.origin[i]) * tile[i] + extent[i] / 2.);
    for offset in [1., -2., 3., 0.] {
        stream.update_camera([cx + offset * tile[0], cy], extent, tile)?;
    }
    event.recv()?;
    show(&mut stream, &mut host, &mut reference, &bytes)?;
    stream.request(view)?;
    show(&mut stream, &mut host, &mut reference, &bytes)?;
    stream.request(TiledRegion::new([10_000_000; 2], [64; 2]))?;
    show(&mut stream, &mut host, &mut reference, &bytes)?;
    println!("sync=ok {:?}", stream.stats());
    stream.close();
    Ok(())
}
