use super::{first_n_words, trim_non_alphanumeric, Reader, Selection, State, RECT_DIST_JITTER};
use crate::clock;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::BoundedText;
use crate::document::TextLocation;
use crate::framebuffer::UpdateMode;
use crate::geom::CycleDir;
use crate::geom::Point;
use crate::geom::Rectangle;
use crate::metadata::Annotation;
use crate::unit::scale_by_dpi;
use crate::view::common::locate_by_id;
use crate::view::menu::{Menu, MenuKind};
use crate::view::named_input::NamedInput;
use crate::view::{AppCmd, EntryId, EntryKind, ViewId};
use crate::view::{Event, Hub, RenderData, RenderQueue, View};

impl Reader {
    pub(super) fn text_location_range(&self) -> Option<[TextLocation; 2]> {
        let mut min_loc = None;
        let mut max_loc = None;
        for chunk in &self.chunks {
            for word in &self.text[&chunk.location] {
                let rect = (word.rect * chunk.scale).to_rect();
                if rect.overlaps(&chunk.frame) {
                    if let Some(ref mut min) = min_loc {
                        if word.location < *min {
                            *min = word.location;
                        }
                    } else {
                        min_loc = Some(word.location);
                    }
                    if let Some(ref mut max) = max_loc {
                        if word.location > *max {
                            *max = word.location;
                        }
                    } else {
                        max_loc = Some(word.location);
                    }
                }
            }
        }

        min_loc.and_then(|min| max_loc.map(|max| [min, max]))
    }

    pub(super) fn go_to_bookmark(
        &mut self,
        dir: CycleDir,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let loc_bkm = self.info.reader.as_ref().and_then(|r| match dir {
            CycleDir::Next => r.bookmarks.range(self.current_page + 1..).next().cloned(),
            CycleDir::Previous => r.bookmarks.range(..self.current_page).next_back().cloned(),
        });

        if let Some(location) = loc_bkm {
            self.go_to_page(location, true, hub, rq, context);
        }
    }

    pub(super) fn go_to_annotation(
        &mut self,
        dir: CycleDir,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let loc_annot = self.info.reader.as_ref().and_then(|r| match dir {
            CycleDir::Next => self.text_location_range().and_then(|[_, max]| {
                r.annotations
                    .iter()
                    .filter(|annot| annot.selection[0] > max)
                    .map(|annot| annot.selection[0])
                    .min()
                    .map(|tl| tl.location())
            }),
            CycleDir::Previous => self.text_location_range().and_then(|[min, _]| {
                r.annotations
                    .iter()
                    .filter(|annot| annot.selection[1] < min)
                    .map(|annot| annot.selection[1])
                    .max()
                    .map(|tl| tl.location())
            }),
        });

        if let Some(location) = loc_annot {
            self.go_to_page(location, true, hub, rq, context);
        }
    }

    #[inline]
    pub(super) fn update_annotations(&mut self) {
        self.annotations.clear();
        if let Some(annotations) = self
            .info
            .reader
            .as_ref()
            .map(|r| &r.annotations)
            .filter(|a| !a.is_empty())
        {
            for chunk in &self.chunks {
                let words = &self.text[&chunk.location];
                if words.is_empty() {
                    continue;
                }
                for annot in annotations {
                    let [start, end] = annot.selection;
                    if (start >= words[0].location && start <= words[words.len() - 1].location)
                        || (end >= words[0].location && end <= words[words.len() - 1].location)
                    {
                        self.annotations
                            .entry(chunk.location)
                            .or_insert_with(Vec::new)
                            .push(annot.clone());
                    }
                }
            }
        }
    }

    pub(super) fn toggle_edit_note(
        &mut self,
        text: Option<String>,
        enable: Option<bool>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::EditNote) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);

            self.toggle_keyboard(false, None, hub, rq, context);
        } else {
            if let Some(false) = enable {
                return;
            }

            let mut edit_note = NamedInput::new(
                "Note".to_string(),
                ViewId::EditNote,
                ViewId::EditNoteInput,
                32,
                context,
            );
            if let Some(text) = text.as_ref() {
                edit_note.set_text(text, &mut RenderQueue::new(), context);
            }

            rq.add(RenderData::new(
                edit_note.id(),
                *edit_note.rect(),
                UpdateMode::Gui,
            ));
            hub.send(Event::Focus(Some(ViewId::EditNoteInput))).ok();

            self.children.push(Box::new(edit_note) as Box<dyn View>);
        }
    }

    pub fn toggle_annotation_menu(
        &mut self,
        annot: &Annotation,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::AnnotationMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let sel = annot.selection;
            let mut entries = vec![
                EntryKind::Command("Dictionnaire".to_string(), EntryId::DefineAnnotation(sel)),
                EntryKind::Separator,
            ];

            if annot.note.is_empty() {
                entries.push(EntryKind::Command(
                    "Supprimer le surlignage".to_string(),
                    EntryId::RemoveAnnotation(sel),
                ));
                entries.push(EntryKind::Separator);
                entries.push(EntryKind::Command(
                    "Ajouter une note".to_string(),
                    EntryId::EditAnnotationNote(sel),
                ));
            } else {
                entries.push(EntryKind::Command(
                    "Supprimer l'annotation".to_string(),
                    EntryId::RemoveAnnotation(sel),
                ));
                entries.push(EntryKind::Separator);
                entries.push(EntryKind::Command(
                    "Modifier la note".to_string(),
                    EntryId::EditAnnotationNote(sel),
                ));
                entries.push(EntryKind::Command(
                    "Supprimer la note".to_string(),
                    EntryId::RemoveAnnotationNote(sel),
                ));
            }

            let selection_menu = Menu::new(
                rect,
                ViewId::AnnotationMenu,
                MenuKind::Contextual,
                entries,
                context,
            );
            rq.add(RenderData::new(
                selection_menu.id(),
                *selection_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children
                .push(Box::new(selection_menu) as Box<dyn View>);
        }
    }

    pub fn toggle_selection_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::SelectionMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }
            let mut entries = vec![
                EntryKind::Command("Dictionnaire".to_string(), EntryId::DefineSelection),
                EntryKind::Command("Rechercher".to_string(), EntryId::SearchForSelection),
            ];

            if self
                .info
                .reader
                .as_ref()
                .map_or(false, |r| !r.page_names.is_empty())
            {
                entries.push(EntryKind::Command(
                    "Aller à".to_string(),
                    EntryId::GoToSelectedPageName,
                ));
            }

            entries.push(EntryKind::Separator);
            entries.push(EntryKind::SubMenu(
                "Annoter".to_string(),
                vec![
                    EntryKind::Command("Surligner".to_string(), EntryId::HighlightSelection),
                    EntryKind::Command("Ajouter une note".to_string(), EntryId::AnnotateSelection),
                    EntryKind::Command(
                        "Ajuster la sélection".to_string(),
                        EntryId::AdjustSelection,
                    ),
                ],
            ));

            let selection_menu = Menu::new(
                rect,
                ViewId::SelectionMenu,
                MenuKind::Contextual,
                entries,
                context,
            );
            rq.add(RenderData::new(
                selection_menu.id(),
                *selection_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children
                .push(Box::new(selection_menu) as Box<dyn View>);
        }
    }

    pub(super) fn toggle_bookmark(&mut self, rq: &mut RenderQueue) {
        if let Some(ref mut r) = self.info.reader {
            if !r.bookmarks.insert(self.current_page) {
                r.bookmarks.remove(&self.current_page);
            }
            self.marks_changed = true;
        }
        let w = self.rect.width() as i32 / 25;
        let min = pt!(self.rect.max.x - w, self.rect.min.y);
        let max = pt!(self.rect.max.x, self.rect.min.y + w);
        rq.add(RenderData::new(self.id, rect![min, max], UpdateMode::Gui));
    }

    pub(super) fn text_excerpt(&self, sel: [TextLocation; 2]) -> Option<String> {
        let [start, end] = sel;
        let parts = self
            .text
            .values()
            .flatten()
            .filter(|bnd| bnd.location >= start && bnd.location <= end)
            .collect::<Vec<_>>();

        if parts.is_empty() {
            return None;
        }

        let mut text = String::new();
        let mut end_offset = 0;

        for p in &parts {
            let (is_dyn, offset) = if let TextLocation::Dynamic(offset) = p.location {
                (true, offset)
            } else {
                (false, 1)
            };
            if text.ends_with('\u{00AD}') {
                text.pop();
            } else if !text.ends_with('-') && !text.is_empty() && offset > end_offset {
                text.push(' ');
            }
            text += &p.text;
            if is_dyn {
                end_offset = offset + p.text.len();
            }
        }

        Some(text)
    }

    /// Opens the dictionary on the first words of `text`.
    pub(super) fn look_up(&self, text: &str, hub: &Hub) {
        let query = trim_non_alphanumeric(&first_n_words(text, 5));
        let language = self.info.language.clone();
        hub.send(Event::Select(EntryId::Launch(AppCmd::Dictionary {
            query,
            language,
        })))
        .ok();
    }

    /// The text of a highlight: the one saved with it, which covers the other pages it runs on,
    /// if it has one.
    pub(super) fn highlighted_text(&mut self, sel: [TextLocation; 2]) -> Option<String> {
        self.find_annotation_ref(sel)
            .map(|annot| annot.text.clone())
            .filter(|text| !text.is_empty())
            .or_else(|| self.text_excerpt(sel))
    }

    fn word_at(&self, center: Point) -> Option<(BoundedText, Rectangle)> {
        let mut found = None;
        let mut dmin = u32::MAX;
        let dmax = (scale_by_dpi(RECT_DIST_JITTER, CURRENT_DEVICE.dpi) as i32).pow(2) as u32;

        for chunk in &self.chunks {
            for word in &self.text[&chunk.location] {
                let rect = (word.rect * chunk.scale).to_rect() - chunk.frame.min + chunk.position;
                let d = center.rdist2(&rect);
                if d < dmax && d < dmin {
                    dmin = d;
                    found = Some((word.clone(), rect));
                }
            }
        }

        found
    }

    fn annotation_of(&self, location: TextLocation) -> Option<Annotation> {
        self.annotations
            .values()
            .flatten()
            .find(|annot| location >= annot.selection[0] && location <= annot.selection[1])
            .cloned()
    }

    pub(super) fn annotation_at(&self, center: Point) -> Option<Annotation> {
        self.word_at(center)
            .and_then(|(word, _)| self.annotation_of(word.location))
    }

    /// Whatever the finger or the next tap was doing with the selection ends with it.
    pub(super) fn drop_selection(&mut self) -> Option<Selection> {
        self.state = State::Idle;
        self.selection.take()
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        self.selection
            .as_ref()
            .and_then(|sel| self.text_excerpt([sel.start, sel.end]))
    }

    pub(super) fn text_rect(&self, sel: [TextLocation; 2]) -> Option<Rectangle> {
        let [start, end] = sel;
        let mut result: Option<Rectangle> = None;

        for chunk in &self.chunks {
            if let Some(words) = self.text.get(&chunk.location) {
                for word in words {
                    if word.location >= start && word.location <= end {
                        let rect =
                            (word.rect * chunk.scale).to_rect() - chunk.frame.min + chunk.position;
                        if let Some(ref mut r) = result {
                            r.absorb(&rect);
                        } else {
                            result = Some(rect);
                        }
                    }
                }
            }
        }

        result
    }

    pub(super) fn selection_rect(&self) -> Option<Rectangle> {
        self.selection
            .as_ref()
            .and_then(|sel| self.text_rect([sel.start, sel.end]))
    }

    pub(super) fn find_annotation_ref(&mut self, sel: [TextLocation; 2]) -> Option<&Annotation> {
        self.info.reader.as_ref().and_then(|r| {
            r.annotations
                .iter()
                .find(|a| a.selection[0] == sel[0] && a.selection[1] == sel[1])
        })
    }

    pub(super) fn find_annotation_mut(
        &mut self,
        sel: [TextLocation; 2],
    ) -> Option<&mut Annotation> {
        self.info.reader.as_mut().and_then(|r| {
            r.annotations
                .iter_mut()
                .find(|a| a.selection[0] == sel[0] && a.selection[1] == sel[1])
        })
    }

    pub(super) fn extend_selection(&mut self, position: Point, rq: &mut RenderQueue) -> bool {
        let mut nearest_word = None;
        let mut dmin = u32::MAX;
        let dmax = (scale_by_dpi(RECT_DIST_JITTER, CURRENT_DEVICE.dpi) as i32).pow(2) as u32;
        let mut rects = Vec::new();

        for chunk in &self.chunks {
            for word in &self.text[&chunk.location] {
                let rect = (word.rect * chunk.scale).to_rect() - chunk.frame.min + chunk.position;
                rects.push((rect, word.location));
                let d = position.rdist2(&rect);
                if d < dmax && d < dmin {
                    dmin = d;
                    nearest_word = Some(word.clone());
                }
            }
        }

        let Some(selection) = self.selection.as_mut() else {
            return true;
        };

        if let Some(word) = nearest_word {
            let old_start = selection.start;
            let old_end = selection.end;
            let (start, end) = word.location.min_max(selection.anchor);

            if start == old_start && end == old_end {
                return true;
            }

            let (start_low, start_high) = old_start.min_max(start);
            let (end_low, end_high) = old_end.min_max(end);

            if start_low != start_high {
                if let Some(mut i) = rects.iter().position(|(_, loc)| *loc == start_low) {
                    let mut rect = rects[i].0;
                    while rects[i].1 < start_high {
                        let next_rect = rects[i + 1].0;
                        if rect.max.y.min(next_rect.max.y) - rect.min.y.max(next_rect.min.y)
                            > rect.height().min(next_rect.height()) as i32 / 2
                        {
                            if rects[i + 1].1 == start_high {
                                if rect.min.x < next_rect.min.x {
                                    rect.max.x = next_rect.min.x;
                                } else {
                                    rect.min.x = next_rect.max.x;
                                }
                                rect.min.y = rect.min.y.min(next_rect.min.y);
                                rect.max.y = rect.max.y.max(next_rect.max.y);
                            } else {
                                rect.absorb(&next_rect);
                            }
                        } else {
                            rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                            rect = next_rect;
                        }
                        i += 1;
                    }
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                }
            }

            if end_low != end_high {
                if let Some(mut i) = rects.iter().rposition(|(_, loc)| *loc == end_high) {
                    let mut rect = rects[i].0;
                    while rects[i].1 > end_low {
                        let prev_rect = rects[i - 1].0;
                        if rect.max.y.min(prev_rect.max.y) - rect.min.y.max(prev_rect.min.y)
                            > rect.height().min(prev_rect.height()) as i32 / 2
                        {
                            if rects[i - 1].1 == end_low {
                                if rect.min.x > prev_rect.min.x {
                                    rect.min.x = prev_rect.max.x;
                                } else {
                                    rect.max.x = prev_rect.min.x;
                                }
                                rect.min.y = rect.min.y.min(prev_rect.min.y);
                                rect.max.y = rect.max.y.max(prev_rect.max.y);
                            } else {
                                rect.absorb(&prev_rect);
                            }
                        } else {
                            rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                            rect = prev_rect;
                        }
                        i -= 1;
                    }
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                }
            }

            selection.start = start;
            selection.end = end;
        }
        true
    }

    pub(super) fn adjust_selection(&mut self, center: Point, rq: &mut RenderQueue) -> bool {
        let mut found = None;
        let mut dmin = u32::MAX;
        let dmax = (scale_by_dpi(RECT_DIST_JITTER, CURRENT_DEVICE.dpi) as i32).pow(2) as u32;
        let mut rects = Vec::new();

        for chunk in &self.chunks {
            for word in &self.text[&chunk.location] {
                let rect = (word.rect * chunk.scale).to_rect() - chunk.frame.min + chunk.position;
                rects.push((rect, word.location));
                let d = center.rdist2(&rect);
                if d < dmax && d < dmin {
                    dmin = d;
                    found = Some((word.clone(), rects.len() - 1));
                }
            }
        }

        let Some(selection) = self.selection.as_mut() else {
            return true;
        };

        if let Some((word, index)) = found {
            let old_start = selection.start;
            let old_end = selection.end;

            let (start, end) = if word.location <= old_start {
                (word.location, old_end)
            } else if word.location >= old_end {
                (old_start, word.location)
            } else {
                let (start_index, end_index) = (
                    rects.iter().position(|(_, loc)| *loc == old_start),
                    rects.iter().position(|(_, loc)| *loc == old_end),
                );
                match (start_index, end_index) {
                    (Some(s), Some(e)) => {
                        if index - s > e - index {
                            (old_start, word.location)
                        } else {
                            (word.location, old_end)
                        }
                    }
                    (Some(..), None) => (word.location, old_end),
                    (None, Some(..)) => (old_start, word.location),
                    (None, None) => (old_start, old_end),
                }
            };

            if start == old_start && end == old_end {
                return true;
            }

            let (start_low, start_high) = old_start.min_max(start);
            let (end_low, end_high) = old_end.min_max(end);

            if start_low != start_high {
                if let Some(mut i) = rects.iter().position(|(_, loc)| *loc == start_low) {
                    let mut rect = rects[i].0;
                    while i < rects.len() - 1 && rects[i].1 < start_high {
                        let next_rect = rects[i + 1].0;
                        if rect.min.y < next_rect.max.y && next_rect.min.y < rect.max.y {
                            if rects[i + 1].1 == start_high {
                                if rect.min.x < next_rect.min.x {
                                    rect.max.x = next_rect.min.x;
                                } else {
                                    rect.min.x = next_rect.max.x;
                                }
                                rect.min.y = rect.min.y.min(next_rect.min.y);
                                rect.max.y = rect.max.y.max(next_rect.max.y);
                            } else {
                                rect.absorb(&next_rect);
                            }
                        } else {
                            rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                            rect = next_rect;
                        }
                        i += 1;
                    }
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                }
            }

            if end_low != end_high {
                if let Some(mut i) = rects.iter().rposition(|(_, loc)| *loc == end_high) {
                    let mut rect = rects[i].0;
                    while i > 0 && rects[i].1 > end_low {
                        let prev_rect = rects[i - 1].0;
                        if rect.min.y < prev_rect.max.y && prev_rect.min.y < rect.max.y {
                            if rects[i - 1].1 == end_low {
                                if rect.min.x > prev_rect.min.x {
                                    rect.min.x = prev_rect.max.x;
                                } else {
                                    rect.max.x = prev_rect.min.x;
                                }
                                rect.min.y = rect.min.y.min(prev_rect.min.y);
                                rect.max.y = rect.max.y.max(prev_rect.max.y);
                            } else {
                                rect.absorb(&prev_rect);
                            }
                        } else {
                            rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                            rect = prev_rect;
                        }
                        i -= 1;
                    }
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
                }
            }

            selection.start = start;
            selection.end = end;
        }
        true
    }

    pub(super) fn on_hold(
        &mut self,
        center: Point,
        id: i32,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        if self.on_turn_label(center, &mut context.fonts) {
            if self.book_turns.end_preview() {
                self.refresh_footer(rq);
            }
            let book = self.progress_bar.book_turns;
            context.settings.reader.progress_bar.book_turns = book;
            let unit = if book { "du livre" } else { "du chapitre" };
            hub.send(Event::Notify(format!(
                "Par défaut : pages restantes {unit}"
            )))
            .ok();
            return true;
        }
        if self.focus.is_some() {
            return true;
        }

        let dmax = (scale_by_dpi(RECT_DIST_JITTER, CURRENT_DEVICE.dpi) as i32).pow(2) as u32;

        if let Some(rect) = self.selection_rect() {
            let d = center.rdist2(&rect);
            if d < dmax {
                self.state = State::Idle;
                let radius = scale_by_dpi(24.0, CURRENT_DEVICE.dpi) as i32;
                self.toggle_selection_menu(
                    Rectangle::from_disk(center, radius),
                    Some(true),
                    rq,
                    context,
                );
            }
            return true;
        }

        if self.open_image_at(center, rq, context) {
            return true;
        }

        if let Some((nearest_word, rect)) = self.word_at(center) {
            let anchor = nearest_word.location;
            if let Some(annot) = self.annotation_of(anchor) {
                let radius = scale_by_dpi(24.0, CURRENT_DEVICE.dpi) as i32;
                self.toggle_annotation_menu(
                    &annot,
                    Rectangle::from_disk(center, radius),
                    Some(true),
                    rq,
                    context,
                );
            } else {
                self.selection = Some(Selection {
                    start: anchor,
                    end: anchor,
                    anchor,
                });
                self.state = State::Selection(id);
                rq.add(RenderData::new(self.id, rect, UpdateMode::Fast));
            }
        }

        true
    }

    pub(super) fn save_note(
        &mut self,
        note: &str,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        let selection = self.drop_selection().map(|sel| [sel.start, sel.end]);

        if let Some(sel) = selection {
            // Empty when a new layout left the words off the page: the note stays.
            let text = self.text_excerpt(sel).unwrap_or_default();
            if text.is_empty() {
                eprintln!("Can't get the excerpt of a note: its selection is off the page.");
            }
            if let Some(r) = self.info.reader.as_mut() {
                r.annotations.push(Annotation {
                    selection: sel,
                    note: note.to_string(),
                    text,
                    modified: clock::local_now(),
                });
            }
            if let Some(rect) = self.text_rect(sel) {
                rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
            }
        } else {
            if let Some(sel) = self.target_annotation.take() {
                if let Some(annot) = self.find_annotation_mut(sel) {
                    annot.note = note.to_string();
                    annot.modified = clock::local_now();
                }
                if let Some(rect) = self.text_rect(sel) {
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                }
            }
        }

        self.marks_changed = true;
        self.update_annotations();
        self.toggle_keyboard(false, None, hub, rq, context);
        true
    }
}
