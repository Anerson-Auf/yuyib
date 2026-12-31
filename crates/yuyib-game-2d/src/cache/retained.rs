//! Храним только маски. Мировые координаты теней всегда берём у выбранной карты.

use super::{Chunk, TileCacheError2d, TileCacheLimits2d, TileQueryCache2d, Versions};
use crate::TileLevels2d;

const MAX_LEVELS: usize = 16;
const MAX_CHUNKS: usize = 65_536;

#[derive(Debug)]
struct Index {
    versions: Versions,
    columns: usize,
    chunks: Vec<Chunk>,
}

#[derive(Debug, Default)]
pub(super) struct Retained {
    pub(super) budget: usize,
    // Самый недавно использованный индекс в конце.
    entries: Vec<Index>,
}

impl TileQueryCache2d {
    /// Оставляет индексы предыдущих карт для возврата без чтения всей сетки.
    /// Бюджет сверх активной карты, до 65 536 чанков (264 байта масок на чанк)
    /// и 16 неактивных карт. Ноль соответствует [`Self::new`].
    /// При нехватке места вытесняются целые карты, начиная с самой давней.
    /// Карта крупнее бюджета работает только в активном слоте.
    /// Прямоугольники теней при переходе собираются заново по запросу.
    #[must_use]
    pub fn retaining(limits: TileCacheLimits2d, max_retained_chunks: usize) -> Self {
        Self {
            retained: Retained {
                budget: max_retained_chunks.min(MAX_CHUNKS),
                entries: Vec::new(),
            },
            ..Self::new(limits)
        }
    }

    /// Число чанков в памяти сверх активной карты.
    #[must_use]
    pub fn retained_chunks(&self) -> usize {
        self.retained.entries.iter().map(|e| e.chunks.len()).sum()
    }

    /// Готовит индекс до отрисовки или запроса физики. Если выбор снят,
    /// возвращает `false` и сохраняет последний индекс. ECS вызывает тот же
    /// путь при первом запросе к участку активной карты.
    ///
    /// # Errors
    ///
    /// Ошибки [`Self::rebuild`] сохраняют активный и отложенные индексы.
    pub fn sync_active(&mut self, levels: &TileLevels2d) -> Result<bool, TileCacheError2d> {
        let Some(level) = levels.active() else {
            return Ok(false);
        };
        self.sync_grid(
            &level.map,
            Some(&level.collision),
            levels.last_changes(),
            levels.active_registration(),
        )?;
        Ok(true)
    }

    pub(super) fn restore(
        &mut self,
        matches: impl Fn(&Versions) -> bool,
    ) -> Result<bool, TileCacheError2d> {
        let Some(index) = self
            .retained
            .entries
            .iter()
            .rposition(|e| matches(&e.versions))
        else {
            return Ok(false);
        };
        // После remove слот для прежнего индекса уже зарезервирован.
        let entry = self.retained.entries.remove(index);
        self.install(entry.versions, entry.columns, entry.chunks)?;
        Ok(true)
    }

    pub(super) fn install(
        &mut self,
        versions: Versions,
        columns: usize,
        chunks: Vec<Chunk>,
    ) -> Result<(), TileCacheError2d> {
        // Пропуск нескольких правок заменяет старую версию того же этажа.
        // Она не должна вытеснять индекс соседнего этажа.
        let replaced = |v: &Versions| {
            v.matches(&versions.tiles, versions.solid.as_ref())
                || v.registration
                    .as_ref()
                    .zip(versions.registration.as_ref())
                    .is_some_and(|(old, new)| std::sync::Arc::ptr_eq(old, new))
        };
        let keep = self.chunks.len() <= self.retained.budget
            && self.versions.as_ref().is_some_and(|v| !replaced(v));
        let entries = &mut self.retained.entries;
        if keep && entries.len() < MAX_LEVELS {
            entries
                .try_reserve(1)
                .map_err(|_| TileCacheError2d::Allocation)?;
        }
        entries.retain(|e| !replaced(&e.versions));
        if keep {
            let mut used =
                self.chunks.len() + entries.iter().map(|e| e.chunks.len()).sum::<usize>();
            while entries.len() >= MAX_LEVELS || used > self.retained.budget {
                used -= entries.remove(0).chunks.len();
            }
            entries.push(Index {
                versions: self.versions.take().expect("active index"),
                columns: self.columns,
                chunks: std::mem::take(&mut self.chunks),
            });
        }
        self.columns = columns;
        self.chunks = chunks;
        self.versions = Some(versions);
        self.shadows = super::shadows::ShadowCache::default();
        Ok(())
    }

    #[cfg(feature = "rapier2d")]
    pub(crate) fn masks(
        &self,
        tiles: &std::sync::Arc<()>,
        solid: &std::sync::Arc<()>,
    ) -> Option<&[Chunk]> {
        // Отдельная маска столкновений может иметь ту же площадь, но другую
        // раскладку по строкам. Поэтому сравниваем обе версии, включая карту.
        if self
            .versions
            .as_ref()
            .is_some_and(|v| v.matches(tiles, Some(solid)))
        {
            return Some(&self.chunks);
        }
        self.retained
            .entries
            .iter()
            .rev()
            .find(|e| e.versions.matches(tiles, Some(solid)))
            .map(|e| e.chunks.as_slice())
    }
}
