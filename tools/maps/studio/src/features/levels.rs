use mapkit::{
    Result,
    world::{
        Address, MAX_BLOCKS, MAX_PORTALS, Manifest, Portal, Sheet, Trip, WorldDocument, WorldReach,
    },
};
use std::path::Path;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Both,
    Forward,
    Route,
    Reach,
    Erase,
}

#[derive(Clone)]
struct Edit {
    manifest: Manifest,
    floor: usize,
    selected: Option<usize>,
}

pub struct Session {
    pub doc: WorldDocument,
    pub floor: usize,
    pub tool: Tool,
    pub start: Option<Address>,
    pub selected: Option<usize>,
    pub cursor: Option<[u32; 2]>,
    pub reveal: bool,
    pub revision: u64,
    pub coverage: Option<WorldReach>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl Session {
    pub fn new(doc: WorldDocument) -> Self {
        Self {
            doc,
            floor: 0,
            tool: Tool::Select,
            start: None,
            selected: None,
            cursor: None,
            reveal: false,
            revision: 0,
            coverage: None,
            undo: vec![],
            redo: vec![],
        }
    }

    pub fn world(&self) -> &Manifest {
        self.doc.manifest()
    }

    pub fn active(&self) -> &Sheet {
        self.doc
            .sheet(self.floor)
            .expect("active floor in a checked world")
    }

    pub fn id(&self) -> &str {
        &self.world().levels[self.floor].id
    }

    fn edit(&self) -> Edit {
        Edit {
            manifest: self.world().clone(),
            floor: self.floor,
            selected: self.selected,
        }
    }

    fn record(&mut self, before: Edit) {
        if before.manifest == *self.world() {
            return;
        }
        if self.undo.len() == 48 {
            self.undo.remove(0);
        }
        self.undo.push(before);
        self.redo.clear();
        self.refresh();
    }

    fn refresh(&mut self) {
        self.revision += 1;
        if let Some(field) = self.coverage.take() {
            self.coverage = self
                .doc
                .reach_with_obstacles(&field.goal, &field.blocked)
                .or_else(|_| self.doc.reach(&field.goal))
                .ok()
                .filter(|r| r.goal_open);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn history(&mut self, undo: bool) -> Result<()> {
        let stack = if undo { &self.undo } else { &self.redo };
        let Some(next) = stack.last().cloned() else {
            return Ok(());
        };
        let current = self.edit();
        self.doc.replace(next.manifest)?;
        if undo {
            self.undo.pop();
            self.redo.push(current);
        } else {
            self.redo.pop();
            self.undo.push(current);
        }
        self.floor = next.floor;
        self.selected = next.selected;
        self.refresh();
        self.reveal = true;
        if self.tool == Tool::Reach {
            self.cursor = None;
        } else {
            self.change_tool(Tool::Select);
        }
        Ok(())
    }

    pub fn change_tool(&mut self, tool: Tool) {
        self.start = None;
        self.cursor = None;
        self.tool = tool;
        if tool != Tool::Reach && self.coverage.take().is_some() {
            self.revision += 1;
        }
    }

    pub fn switch(&mut self, floor: usize) {
        if floor < self.world().levels.len() {
            self.floor = floor;
            self.cursor = None;
        }
    }

    pub fn cycle(&mut self, next: bool) {
        let len = self.world().levels.len();
        self.switch((self.floor + if next { 1 } else { len - 1 }) % len);
    }

    pub fn add(&mut self, path: &Path) -> Result<()> {
        let before = self.edit();
        let mut n = 1;
        while self.world().index(&format!("Этаж{n}")).is_ok() {
            n += 1;
        }
        self.doc.add_map(path, &format!("Этаж{n}"))?;
        self.switch(self.world().levels.len() - 1);
        self.selected = None;
        self.record(before);
        Ok(())
    }

    pub fn rename(&mut self, id: &str) -> Result<()> {
        let before = self.edit();
        self.doc.rename_level(self.floor, id.trim())?;
        self.start = None;
        self.record(before);
        Ok(())
    }

    pub fn reorder(&mut self, to: usize) -> Result<()> {
        let before = self.edit();
        if to >= self.world().levels.len() {
            return Err("Этаж не найден".into());
        }
        let mut next = before.manifest.clone();
        let level = next.levels.remove(self.floor);
        next.levels.insert(to, level);
        self.doc.replace(next)?;
        self.floor = to;
        self.record(before);
        Ok(())
    }

    pub fn remove(&mut self) -> Result<()> {
        let before = self.edit();
        self.doc.remove_level(self.floor)?;
        self.switch(self.floor.min(self.world().levels.len() - 1));
        self.selected = None;
        self.change_tool(Tool::Select);
        self.record(before);
        Ok(())
    }

    pub fn reload(&mut self) -> Result<()> {
        self.doc.reload_maps()?;
        self.refresh();
        self.start = None;
        self.cursor = None;
        Ok(())
    }

    pub fn clear_route(&mut self) -> Result<()> {
        let mut next = self.world().clone();
        next.route = None;
        self.apply(next, self.selected)
    }

    fn apply(&mut self, next: Manifest, selected: Option<usize>) -> Result<()> {
        let before = self.edit();
        self.doc.replace(next)?;
        self.record(before);
        self.start = None;
        self.selected = selected;
        self.reveal = true;
        Ok(())
    }

    pub fn delete(&mut self, i: usize) -> Result<()> {
        let mut next = self.world().clone();
        if i >= next.portals.len() {
            return Err("Переход не найден".into());
        }
        next.portals.remove(i);
        self.apply(next, None)
    }

    pub fn toggle(&mut self, i: usize) -> Result<()> {
        let mut next = self.world().clone();
        let portal = next.portals.get_mut(i).ok_or("Переход не найден")?;
        if !portal.two_way && self.outgoing(&portal.to).is_some() {
            return Err("На другом этаже из этой клетки уже есть выход".into());
        }
        portal.two_way = !portal.two_way;
        self.apply(next, Some(i))
    }

    pub fn reverse(&mut self, i: usize) -> Result<()> {
        let mut next = self.world().clone();
        let portal = next.portals.get_mut(i).ok_or("Переход не найден")?;
        if !portal.two_way && self.outgoing(&portal.to).is_some() {
            return Err("Из точки прибытия уже есть другой выход".into());
        }
        std::mem::swap(&mut portal.from, &mut portal.to);
        self.apply(next, Some(i))
    }

    pub fn focus(&mut self, i: usize, arrival: bool) {
        let Some(link) = self.world().portals.get(i) else {
            return;
        };
        let dest = if arrival { &link.to } else { &link.from };
        let Ok(level) = self.world().index(&dest.level) else {
            return;
        };
        let cell = dest.cell;
        if self.tool != Tool::Reach {
            self.change_tool(Tool::Select);
        }
        self.switch(level);
        self.cursor = Some(cell);
        self.selected = Some(i);
        self.reveal = true;
    }

    fn outgoing(&self, at: &Address) -> Option<usize> {
        self.world()
            .portals
            .iter()
            .position(|p| p.from == *at || (p.two_way && p.to == *at))
    }

    fn at(&self, at: &Address) -> Result<Option<usize>> {
        if let Some(i) = self.outgoing(at) {
            return Ok(Some(i));
        }
        let mut arrivals = self
            .world()
            .portals
            .iter()
            .enumerate()
            .filter(|(_, p)| p.to == *at);
        let first = arrivals.next().map(|(i, _)| i);
        if arrivals.next().is_some() {
            return Err("Здесь сходятся несколько переходов. Выберите нужный в списке".into());
        }
        Ok(first)
    }

    pub fn obstacles(&self) -> &[Address] {
        self.coverage.as_ref().map_or(&[], |r| &r.blocked)
    }

    fn inspect(&self, goal: &Address, blocked: &[Address]) -> Result<WorldReach> {
        let field = self
            .doc
            .reach_with_obstacles(goal, blocked)
            .map_err(|e| e.to_string())?;
        if !field.goal_open {
            return Err("Для проверки выберите открытую клетку".into());
        }
        Ok(field)
    }

    pub fn toggle_obstacle(&mut self, cell: [u32; 2]) -> Result<()> {
        let Some(report) = &self.coverage else {
            return Err("Сначала выберите цель проверки".into());
        };
        let at = Address {
            level: self.id().into(),
            cell,
        };
        if !self.active().walkable(cell) {
            return Err("Закрыть можно только свободную клетку".into());
        }
        if report.goal == at {
            return Err("Чтобы закрыть эту клетку, перенесите цель проверки".into());
        }
        let mut blocked = report.blocked.clone();
        if let Some(i) = blocked.iter().position(|a| a == &at) {
            blocked.remove(i);
        } else {
            if blocked.len() >= MAX_BLOCKS {
                return Err(format!(
                    "Можно закрыть до {MAX_BLOCKS} клеток. Откройте одну из них"
                ));
            }
            blocked.push(at);
        }
        self.coverage = Some(self.inspect(&report.goal, &blocked)?);
        self.revision += 1;
        self.cursor = Some(cell);
        Ok(())
    }

    pub fn clear_obstacles(&mut self) -> Result<()> {
        if let Some(report) = &self.coverage
            && !report.blocked.is_empty()
        {
            self.coverage = Some(self.inspect(&report.goal, &[])?);
            self.revision += 1;
        }
        Ok(())
    }

    pub fn step_cursor(&mut self, dx: i32, dy: i32) {
        let [w, h] = self.active().grid();
        let [x, y] = self.cursor.unwrap_or([w / 2, h / 2]);
        self.cursor = Some([
            x.saturating_add_signed(dx).min(w - 1),
            y.saturating_add_signed(dy).min(h - 1),
        ]);
    }

    pub fn click(&mut self, cell: [u32; 2]) -> Result<()> {
        let at = Address {
            level: self.id().into(),
            cell,
        };
        self.cursor = Some(cell);
        match self.tool {
            Tool::Select => {
                self.selected = self.at(&at)?;
                self.reveal = true;
            }
            Tool::Reach => {
                if !self.active().walkable(cell) {
                    return Err("Для проверки выберите цель на свободной клетке".into());
                }
                if self.coverage.as_ref().is_some_and(|field| field.goal == at) {
                    return Ok(());
                }
                if self.obstacles().contains(&at) {
                    return Err("Сначала откройте клетку через Shift и щелчок".into());
                }
                self.coverage = Some(self.inspect(&at, self.obstacles())?);
                self.revision += 1;
                self.selected = None;
            }
            Tool::Erase => {
                if let Some(index) = self.at(&at)? {
                    self.delete(index)?;
                } else if self
                    .world()
                    .route
                    .as_ref()
                    .is_some_and(|r| r.start == at || r.goal == at)
                {
                    self.clear_route()?;
                }
            }
            tool => {
                if !self.active().walkable(cell) {
                    return Err("Выберите клетку пола без стены".into());
                }
                let linking = tool != Tool::Route;
                if linking && self.world().levels.len() < 2 {
                    return Err("Сначала добавьте второй этаж".into());
                }
                if linking && self.world().portals.len() >= MAX_PORTALS {
                    return Err(format!("В проекте уже {MAX_PORTALS} переходов"));
                }
                if linking
                    && (self.start.is_none() || tool == Tool::Both)
                    && self.outgoing(&at).is_some()
                {
                    return Err("Из этой клетки уже есть переход".into());
                }
                let Some(start) = self.start.clone() else {
                    self.start = Some(at);
                    self.selected = None;
                    if linking && self.world().levels.len() == 2 {
                        self.cycle(true);
                    }
                    return Ok(());
                };
                let mut next = self.world().clone();
                if linking {
                    if start.level == at.level {
                        return Err("Конец перехода должен быть на другом этаже".into());
                    }
                    let index = next.portals.len();
                    next.portals.push(Portal {
                        from: start,
                        to: at,
                        two_way: tool == Tool::Both,
                    });
                    self.apply(next, Some(index))?;
                } else {
                    next.route = Some(Trip { start, goal: at });
                    self.apply(next, None)?;
                }
            }
        }
        Ok(())
    }
}
