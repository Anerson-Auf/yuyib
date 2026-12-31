use std::{convert::Infallible, fs::File, sync::mpsc};
use yuyib_2d::Texture;
use yuyib_assets::{AssetLoader, Assets};
use yuyib_tiled::cook::world::stream::{
    AssetLoadSubmitError, LdtkWorldStream, WorldJob, WorldRequest,
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Host = AssetLoader<(), Infallible>;
pub const LOWER: &str = "00000000-0000-4000-8000-000000000001";
pub const UPPER: &str = "00000000-0000-4000-8000-000000000002";

pub fn submit(
    host: &mut Host,
    event: &mut Option<mpsc::Receiver<()>>,
    job: WorldJob,
) -> std::result::Result<(), AssetLoadSubmitError> {
    let (wake, wait) = mpsc::sync_channel(1);
    *event = Some(wait);
    host.try_load("LDtk floor", move |_| {
        job();
        let _ = wake.try_send(());
        Ok(())
    })
    .map(drop)
}

pub fn wait(
    stream: &mut LdtkWorldStream<File>,
    textures: &Assets<Texture>,
    host: &mut Host,
    ticket: WorldRequest,
) -> Result<()> {
    let mut expected = Some(ticket);
    while !stream.is_idle() {
        let mut event = None;
        let ready = stream.poll(textures, |job| submit(host, &mut event, job))?;
        // В приложении достаточно одного poll за кадр. Консоль ждёт сигнал
        // только после постановки задачи и не опрашивает очередь в цикле.
        if let Some(wait) = event {
            wait.recv()?;
        }
        if let Some(ticket) = ready {
            if expected.take() != Some(ticket) {
                return Err("wrong LDtk request".into());
            }
            for image in stream.images() {
                // На этом месте хост декодирует image.png для image.handle
                // при первой загрузке, сохраняя общую текстуру между этажами.
                if !image.png.starts_with(b"\x89PNG") || textures.get(image.handle).is_none() {
                    return Err("invalid atlas delivery".into());
                }
            }
        }
    }

    if expected.is_some() {
        return Err("missing floor transition".into());
    }
    Ok(())
}
