//! The document, active selection and preview share source indices. Actions
//! from an earlier inspector must never mutate a later selection.

use super::{
    graph::Graph,
    history::{Edit, History},
    play::Play,
    rules::List,
    search,
    sheet::Sheet,
    storage,
};
use std::path::PathBuf;
use yuyib::gameplay::dialogue::json::DialogueFile;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Field {
    Text,
    Caption(usize),
    NewNode(Option<usize>),
    NewChoice,
    Search,
    Speaker,
    Key,
    Value,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Confirm {
    SaveNumbered,
    RemoveNode,
    RemoveChoice(usize),
    RemoveRule,
    Discard,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Fit,
    Reveal,
    Zoom(i8),
    Arrange,
    Next(i8),
    Select(usize),
    Undo,
    Redo,
    Start,
    Save,
    Write(Field),
    Ask(Confirm),
    Accept,
    Cancel,
    Open(usize),
    Follow(usize),
    Link(usize),
    End(usize),
    Preview,
    Back,
    Choose(usize),
    Finish,
    Restart,
    Page(i8),
    Match(i8),
    Rules(List),
    Rule(Option<usize>),
    Kind(i8),
    ApplyRule,
    Read,
}

pub(super) struct Board {
    pub history: History,
    pub graph: Graph,
    pub selected: usize,
    pub play: Option<Play>,
    pub linking: Option<usize>,
    pub choice: Option<usize>,
    pub page: usize,
    pub sheet: Option<Sheet>,
    pub reading: bool,
    pub confirm: Option<Confirm>,
    pub field: Option<Field>,
    pub query: String,
    pub results: Vec<usize>,
    pub message: String,
    pub warning: bool,
    pub revision: u64,
    pub exit: bool,
    pub input: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub last_copy: Option<PathBuf>,
}

impl Board {
    pub(super) fn new(file: DialogueFile, input: Option<PathBuf>, out: Option<PathBuf>) -> Self {
        let graph = Graph::new(&file);
        Self {
            history: History::new(file),
            selected: graph.layout.start,
            graph,
            input,
            out,
            sheet: None,
            reading: false,
            play: None,
            linking: None,
            choice: None,
            page: 0,
            confirm: None,
            field: None,
            query: String::new(),
            results: Vec::new(),
            message: String::new(),
            warning: false,
            revision: 0,
            exit: false,
            last_copy: None,
        }
    }

    pub(super) fn file(&self) -> &DialogueFile {
        self.history.file()
    }

    pub(super) fn notify(&mut self, message: impl Into<String>, warning: bool) {
        self.message = message.into();
        self.warning = warning;
        self.touch();
    }
    pub(super) fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn perform(&mut self, cmd: Action) {
        if self.exit {
            return;
        }
        self.warning = false;
        self.message.clear();
        if let Err(e) = self.command(cmd) {
            self.notify(e, true);
        }
        self.touch();
    }

    fn command(&mut self, cmd: Action) -> Result<(), String> {
        use Action::*;
        if cmd == Cancel {
            self.cancel();
            return Ok(());
        }
        if let Some(confirm) = self.confirm {
            if cmd == Accept {
                self.confirm = None;
                match confirm {
                    Confirm::Discard => self.exit = true,
                    Confirm::SaveNumbered => self.save(true)?,
                    Confirm::RemoveNode => self.edit(Edit::RemoveNode(self.selected))?,
                    Confirm::RemoveChoice(choice) => self.edit(Edit::RemoveChoice {
                        node: self.selected,
                        choice,
                    })?,
                    Confirm::RemoveRule => {
                        if let Some(sheet) = &mut self.sheet {
                            sheet.remove(&mut self.history, self.selected)?;
                            self.page = 0;
                        }
                    }
                }
            }
            return Ok(());
        }
        if self.field.is_some() {
            if self.field == Some(Field::Search) {
                if let Match(direction) = cmd {
                    self.next_match(direction);
                }
                if cmd == Accept && !self.results.is_empty() {
                    self.cancel();
                }
            }
            return Ok(());
        }
        if cmd == Read {
            self.reading = !self.reading;
            self.page = 0;
            return Ok(());
        }
        if let Page(n) = cmd {
            self.page = self.page.saturating_add_signed(n as isize);
            return Ok(());
        }
        if self.reading {
            return Ok(());
        }
        if let Some(sheet) = &mut self.sheet {
            match cmd {
                Rule(index) => sheet.open(&self.history.file().nodes[self.selected], index)?,
                Kind(n) => sheet.cycle(n),
                ApplyRule => {
                    sheet.save(&mut self.history, self.selected)?;
                    self.message = "Правило сохранено".into();
                    self.page = 0;
                }
                Write(f @ (Field::Key | Field::Value)) => self.field = Some(f),
                Ask(Confirm::RemoveRule) => self.confirm = Some(Confirm::RemoveRule),
                _ => {}
            }
            return Ok(());
        }
        match cmd {
            Fit => self.graph.fit(),
            Reveal => self.graph.reveal(self.selected),
            Zoom(step) => self.graph.zoom(step),
            Preview if self.play.is_some() => self.leave_preview(),
            Preview | Restart => {
                self.play = Some(Play::start(self.file())?);
                self.follow_play();
            }
            _ if self.play.is_some() => {
                let p = self.play.as_mut().unwrap();
                match cmd {
                    Back => {
                        p.back();
                    }
                    Choose(i) => p.choose(i)?,
                    Finish => p.finish()?,
                    _ => return Ok(()),
                }
                self.follow_play();
            }
            _ => self.document_command(cmd)?,
        }
        Ok(())
    }

    fn document_command(&mut self, cmd: Action) -> Result<(), String> {
        use Action::*;
        let node = self.selected;
        match cmd {
            Select(i) if i < self.file().nodes.len() => {
                if let Some(choice) = self.linking {
                    self.edit(Edit::Link {
                        node,
                        choice,
                        to: Some(i),
                    })?;
                    self.select(i, true);
                } else {
                    self.select(i, false);
                }
            }
            Next(n) => {
                let index = cycle(
                    self.graph.target.unwrap_or(node),
                    self.file().nodes.len(),
                    n,
                );
                if self.linking.is_some() {
                    self.graph.target = Some(index);
                    self.graph.reveal(index);
                } else {
                    self.select(index, true);
                }
            }
            Arrange => self.graph.arrange(self.history.file()),
            Save => self.save(self.last_copy.is_some())?,
            Undo | Redo => {
                let id = self.file().nodes[node].id.clone();
                let changed = if cmd == Undo {
                    self.history.undo()
                } else {
                    self.history.redo()
                };
                if changed {
                    self.refresh(Some(&id));
                    self.message = if cmd == Undo {
                        "Правка отменена"
                    } else {
                        "Правка возвращена"
                    }
                    .into();
                }
            }
            Start => self.edit(Edit::Start(node))?,
            Rules(list) => {
                self.sheet = Some(Sheet::new(list));
                self.page = 0;
            }
            Write(field) => {
                if field == Field::Search {
                    self.update_search(self.query.clone());
                }
                self.field = Some(field);
            }
            Open(i) => {
                self.choice = Some(i);
            }
            Follow(i) => {
                let target = self
                    .graph
                    .layout
                    .edges
                    .iter()
                    .find(|e| e.from == node && e.choice == i)
                    .map(|e| e.to);
                if let Some(index) = target {
                    self.select(index, true);
                }
            }
            Link(i) => {
                self.linking = Some(i);
                self.graph.target = Some(node);
                self.graph.fit();
            }
            End(choice) => self.edit(Edit::Link {
                node,
                choice,
                to: None,
            })?,
            Ask(confirmation) => self.confirm = Some(confirmation),
            _ => {}
        }
        Ok(())
    }

    fn save(&mut self, continue_series: bool) -> Result<(), String> {
        let out = self.out.as_deref();
        let copy = if let Some(path) = out
            && continue_series
        {
            storage::save_next(self.file(), path)?
        } else {
            match storage::save_copy(self.file(), self.input.as_deref(), out) {
                Ok(path) => path,
                Err(_)
                    if out.is_some_and(|p| {
                        p.extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("ydialogue"))
                            && p.symlink_metadata().is_ok()
                    }) =>
                {
                    self.confirm = Some(Confirm::SaveNumbered);
                    return Ok(());
                }
                Err(e) => return Err(e),
            }
        };
        self.history.mark_saved();
        self.message = format!(
            "Сохранено  ·  {}",
            copy.file_name().unwrap_or_default().to_string_lossy()
        );
        self.last_copy = Some(copy);
        Ok(())
    }

    pub(super) fn select(&mut self, index: usize, reveal: bool) {
        self.selected = index;
        self.choice = None;
        self.linking = None;
        self.graph.target = None;
        self.page = 0;
        if reveal {
            self.graph.reveal(index);
        }
        self.touch();
    }

    fn follow_play(&mut self) {
        self.choice = None;
        self.linking = None;
        self.page = 0;
        if let Some(index) = self.play.as_ref().and_then(Play::node) {
            self.select(index, true);
        }
    }

    fn leave_preview(&mut self) {
        self.play = None;
        self.page = 0;
        self.graph.reveal(self.selected);
    }

    pub(super) fn cancel(&mut self) {
        if self.confirm.take().is_some() {
            return;
        }
        if self.field.take().is_some() {
            self.results.clear();
            return;
        }
        if self.reading {
            self.reading = false;
            self.page = 0;
            return;
        }
        if let Some(sheet) = &mut self.sheet {
            if !sheet.cancel() {
                self.sheet = None;
                self.page = 0;
            }
            return;
        }
        if self.graph.abort() {
            return;
        }
        if self.linking.take().is_some() {
            self.graph.target = None;
            return;
        }
        if self.choice.take().is_some() {
            return;
        }
        self.leave_preview();
    }

    pub(super) fn try_close(&mut self) -> bool {
        let draft = self.sheet.as_ref().is_some_and(|s| s.draft.is_some());
        if self.exit
            || (!self.history.dirty() && !draft && self.field.is_none_or(|f| f == Field::Search))
        {
            true
        } else {
            self.confirm = Some(Confirm::Discard);
            self.graph.abort();
            self.touch();
            false
        }
    }

    pub(super) fn update_search(&mut self, query: String) {
        self.results = search::find(self.file(), &query, &self.graph.layout.reachable);
        self.query = query;
        if let Some(&first) = self.results.first()
            && !self.query.trim().is_empty()
        {
            self.select(first, true);
        }
        self.touch();
    }

    fn next_match(&mut self, direction: i8) {
        if self.results.is_empty() {
            return;
        }
        let current = self.results.iter().position(|&n| n == self.selected);
        let at = current.map_or(0, |i| cycle(i, self.results.len(), direction));
        self.select(self.results[at], true);
    }

    pub(super) fn submit(&mut self, text: String) {
        let Some(field) = self.field else {
            return;
        };
        let node = self.selected;
        let edit = match field {
            Field::Text => Edit::Text { node, text },
            Field::Speaker => Edit::Speaker { node, text },
            Field::Caption(choice) => Edit::Caption { node, choice, text },
            Field::NewChoice => Edit::AddChoice { node, text },
            Field::Key | Field::Value => {
                if let Some(sheet) = &mut self.sheet {
                    if field == Field::Key {
                        sheet.set_key(text);
                    } else {
                        sheet.set_value(text);
                    }
                }
                self.field = None;
                self.notify("", false);
                return;
            }
            Field::NewNode(choice) => Edit::AddNode {
                from: choice.map(|i| (node, i)),
                text,
            },
            Field::Search => {
                self.perform(Action::Accept);
                return;
            }
        };
        match self.edit(edit) {
            Ok(()) => {
                self.field = None;
                self.notify("Правка применена", false);
            }
            Err(err) => self.notify(err, true),
        }
    }

    pub(super) fn edit(&mut self, edit: Edit) -> Result<(), String> {
        let added = matches!(edit, Edit::AddNode { .. });
        let added_choice = matches!(edit, Edit::AddChoice { .. });
        let structural = matches!(
            edit,
            Edit::Start(_)
                | Edit::Link { .. }
                | Edit::AddNode { .. }
                | Edit::RemoveNode(_)
                | Edit::RemoveChoice { .. }
        );
        let anchor = self.file().nodes[self.selected].id.clone();
        if self.history.apply(edit)? {
            if structural {
                self.refresh(if added { None } else { Some(&anchor) });
            } else if added_choice {
                self.choice = self.file().nodes[self.selected]
                    .choices
                    .len()
                    .checked_sub(1);
            }
            self.touch();
        }
        Ok(())
    }

    fn refresh(&mut self, id: Option<&str>) {
        let file = self.history.file();
        self.graph.arrange(file);
        let index = id.map_or(file.nodes.len() - 1, |id| {
            file.nodes
                .iter()
                .position(|n| n.id == id)
                .unwrap_or(self.graph.layout.start)
        });
        self.select(index, true);
    }
}

fn cycle(index: usize, count: usize, by: i8) -> usize {
    (index as isize + isize::from(by)).rem_euclid(count as isize) as usize
}
