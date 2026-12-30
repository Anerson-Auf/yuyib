use super::{ChunkEdits, ChunkMap, ChunkStream, ImportedTiledMap, Result, Row, SOLID, Target};
use crate::{
    TiledRegion,
    cook::{
        chunks::{
            ChunkError, ChunkFrame,
            stream::{AssetLoadSubmitError, ChunkJob, ChunkRequest, ChunkStreamError},
        },
        decode::unpack_cell,
        encode::cell_code,
    },
};
use std::io::{Read, Seek};

/// Окно с привязкой к поколению и исходными значениями только изменённых клеток.
/// В кэше и в пуле остаются исходные данные.
#[derive(Debug)]
pub struct EditableWindow {
    frame: ChunkFrame,
    request: Option<ChunkRequest>,
    target: Target,
    originals: Vec<Row>,
}

impl<R: Read + Seek> ChunkMap<R> {
    /// Возвращает исходное окно. Примените актуальный набор через [`EditableWindow::apply`].
    ///
    /// # Errors
    /// Те же ошибки, что у [`ChunkMap::load`].
    pub fn load_editable(
        &mut self,
        region: TiledRegion,
    ) -> std::result::Result<EditableWindow, ChunkError> {
        let frame = self.load(region)?;
        Ok(EditableWindow::new(frame, None, &self.catalog.target))
    }

    /// Выбирает исходное окно по камере в мировых единицах.
    ///
    /// # Errors
    /// Те же ошибки, что у [`ChunkMap::load_camera`].
    pub fn load_camera_editable(
        &mut self,
        center: [f64; 2],
        viewport: [f64; 2],
        tile_size: [f64; 2],
    ) -> std::result::Result<EditableWindow, ChunkError> {
        let frame = self.load_camera(center, viewport, tile_size)?;
        Ok(EditableWindow::new(frame, None, &self.catalog.target))
    }
}

impl<R: Read + Seek + Send + 'static> ChunkStream<R> {
    /// Один обычный [`ChunkStream::poll`] с выдачей редактируемого окна.
    /// Правки остаются у хоста, в том числе пока пул читает страницы.
    ///
    /// # Errors
    /// Те же ошибки, что у [`ChunkStream::poll`].
    pub fn poll_editable(
        &mut self,
        submit: impl FnOnce(ChunkJob) -> std::result::Result<(), AssetLoadSubmitError>,
    ) -> std::result::Result<Option<EditableWindow>, ChunkStreamError> {
        let Some(delivery) = self.poll(submit)? else {
            return Ok(None);
        };
        let target = self.edit_target.as_ref().ok_or(ChunkStreamError::Closed)?;
        Ok(Some(EditableWindow::new(
            delivery.frame,
            Some(delivery.request),
            target,
        )))
    }
}

impl EditableWindow {
    fn new(frame: ChunkFrame, request: Option<ChunkRequest>, target: &Target) -> Self {
        Self {
            frame,
            request,
            target: target.clone(),
            originals: Vec::new(),
        }
    }

    /// Запрос фоновой доставки либо `None` для синхронного чтения.
    #[must_use]
    pub fn request(&self) -> Option<ChunkRequest> {
        self.request
    }

    /// Текущее содержимое и исходные счётчики чтения страниц.
    #[must_use]
    pub fn frame(&self) -> &ChunkFrame {
        &self.frame
    }

    /// Передаёт окно приложению для обычной привязки текстур и навигации.
    #[must_use]
    pub fn into_frame(self) -> ChunkFrame {
        self.frame
    }

    /// Снимает все наложения этого окна без обращения к читателю.
    pub fn restore_source(&mut self) {
        for row in self.originals.drain(..) {
            replace(&mut self.frame.map, row);
        }
    }

    /// Полностью заменяет правки в выданном окне. При повторном вызове
    /// учитывает и изменения, и сбросы без повторного чтения страниц.
    /// Возвращает число наложенных записей в пределах окна.
    ///
    /// # Errors
    /// Набор другой карты или другого открытия не меняет окно.
    pub fn apply(&mut self, edits: &ChunkEdits) -> Result<usize> {
        self.target.check(&edits.target)?;
        let map = &self.frame.map;
        let region = TiledRegion::new(map.tile_origin, map.grid);
        let visible = visible_rows(&edits.rows, region);
        let count = visible.clone().map(<[Row]>::len).sum::<usize>();
        self.restore_source();
        self.originals.reserve_exact(count);
        for &row in visible.flatten() {
            self.originals.push(replace(&mut self.frame.map, row));
        }
        Ok(count)
    }
}

// Rows are ordered by (y, x, layer). Skip empty scanlines and distant records
// in an occupied scanline, including at the signed coordinate limits.
fn visible_rows(rows: &[Row], region: TiledRegion) -> impl Iterator<Item = &[Row]> + Clone {
    let [left, top] = region.origin;
    let [right, bottom] = region.last_tile().expect("checked delivered window");
    let mut rest = &rows[rows.partition_point(|row| row.key.y < top)..];
    std::iter::from_fn(move || {
        let y = rest.first()?.key.y;
        if y > bottom {
            return None;
        }
        let end = rest.partition_point(|r| r.key.y == y);
        let (line, next) = rest.split_at(end);
        rest = next;
        let from = line.partition_point(|r| r.key.x < left);
        let to = line.partition_point(|r| r.key.x <= right);
        Some(&line[from..to])
    })
}

impl ChunkEdits {
    pub(in crate::cook) fn overlay_level(&self, map: &mut ImportedTiledMap) -> bool {
        let source = &self.target.0;
        if source.grid != Some(map.grid)
            || map.tile_origin != [0; 2]
            || source.layers != map.visual_layers.len()
            || source.regions != map.region_count()
        {
            return false;
        }
        for &row in &self.rows {
            replace(map, row);
        }
        true
    }
}

fn replace(map: &mut ImportedTiledMap, mut row: Row) -> Row {
    let x = row.key.x.abs_diff(map.tile_origin[0]) as usize;
    let y = row.key.y.abs_diff(map.tile_origin[1]) as usize;
    let i = y * map.grid[0] as usize + x;
    if row.key.layer == SOLID {
        row.code = u32::from(std::mem::replace(&mut map.solid[i], row.code == 1));
    } else {
        let layer = &mut map.visual_layers[row.key.layer as usize];
        let saved = cell_code(layer.cells[i], layer.flips[i]);
        (layer.cells[i], layer.flips[i]) = unpack_cell(row.code);
        row.code = saved;
    }
    row
}
