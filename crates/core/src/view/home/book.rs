use super::preview;
use crate::color::{BLACK, GRAY02, GRAY08, GRAY10};
use crate::color::{TEXT_INVERTED_HARD, TEXT_NORMAL};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::HumanSize;
use crate::font::{font_from_style, Fonts};
use crate::font::{
    MD_AUTHOR, MD_AUTHOR_SMALL, MD_KIND, MD_SIZE, MD_TITLE, MD_TITLE_SMALL, MD_YEAR,
};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::{halves, BorderSpec, CornerSpec, Rectangle};
use crate::gesture::GestureEvent;
use crate::metadata::{Info, Status};
use crate::settings::FirstColumn;
use crate::unit::scale_by_dpi;
use crate::view::{Bus, Event, Hub, Id, RenderData, RenderQueue, View, ID_FEEDER, THICKNESS_SMALL};
use std::path::PathBuf;

const PROGRESS_HEIGHT: f32 = 10.0; // size of reading progress bars
const PROGRESS_GAP: f32 = 16.0; // space between a progress bar and its percentage

pub struct Book {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    info: Info,
    index: usize,
    first_column: FirstColumn,
    cover_view: bool,
    cover_image_gamma: f32,
    cover_image_cache_size: usize,
    preview_path: Option<PathBuf>,
    active: bool,
}

impl Book {
    /// The title as drawn, and the line under it.
    fn heading(&self) -> (String, &str) {
        if self.first_column == FirstColumn::TitleAndAuthor {
            return (self.info.title(), self.info.byline());
        }
        let path = &self.info.file.path;
        let filename = (if self.cover_view {
            path.file_name()
        } else {
            path.file_stem()
        })
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default();
        (filename, "")
    }

    pub fn new(
        rect: Rectangle,
        info: Info,
        index: usize,
        first_column: FirstColumn,
        cover_view: bool,
        preview_path: Option<PathBuf>,
        cover_image_gamma: f32,
        cover_image_cache_size: usize,
    ) -> Book {
        Book {
            id: ID_FEEDER.next(),
            rect,
            children: Vec::new(),
            info,
            index,
            first_column,
            cover_view,
            cover_image_gamma,
            cover_image_cache_size,
            preview_path,
            active: false,
        }
    }
}

impl View for Book {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        bus: &mut Bus,
        rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Gesture(GestureEvent::Tap(center)) if self.rect.includes(center) => {
                self.active = true;
                rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
                hub.send(Event::Open(Box::new(self.info.clone()))).ok();
                true
            }
            Event::Gesture(GestureEvent::HoldFingerShort(center, ..))
                if self.rect.includes(center) =>
            {
                let pt = pt!(center.x, self.rect.center().y);
                bus.push_back(Event::ToggleBookMenu(Rectangle::from_point(pt), self.index));
                true
            }
            Event::RefreshBookPreview(ref path, ref preview_path) => {
                if self.info.file.path == *path {
                    self.preview_path = preview_path.clone();
                    rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
                    true
                } else {
                    false
                }
            }
            Event::Invalid(ref path) => {
                if self.info.file.path == *path {
                    self.active = false;
                    rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        let dpi = CURRENT_DEVICE.dpi;

        let scheme = if self.active {
            TEXT_INVERTED_HARD
        } else {
            TEXT_NORMAL
        };

        fb.draw_rectangle(&self.rect, scheme[0]);

        // Dithering/thresholding depends on polarity and pixel position. Keep
        // the existing post-draw inversion for those display transforms.
        let invert_after_draw = fb.inverted() && fb.dithered();
        let inverted_preview = fb.inverted() && !invert_after_draw;
        let file_info = &self.info.file;

        let (title, author) = self.heading();

        let kind = file_info.kind.to_uppercase();

        if self.cover_view {
            let (x_height, line_height, padding) = {
                let font = font_from_style(fonts, &MD_TITLE_SMALL, dpi);
                let x_height = font.x_heights.1 as i32;
                let line_height = font.line_height();
                (x_height, line_height, font.em() as i32)
            };

            let cover_height = 3 * self.rect.height() as i32 / 4;

            if let Some(preview_path) = self.preview_path.as_ref() {
                let cover_width = 3 * cover_height / 4;
                if let Some(pixmap) = preview::load(
                    preview_path,
                    cover_width,
                    cover_height,
                    CURRENT_DEVICE.color_samples(),
                    self.cover_image_gamma,
                    inverted_preview,
                    self.cover_image_cache_size,
                ) {
                    let dx = (self.rect.width() as i32 - pixmap.width as i32) / 2;
                    let dy = (cover_height - pixmap.height as i32) / 2;
                    let pt = pt!(self.rect.min.x + dx, self.rect.min.y + dy + x_height / 2);
                    fb.draw_pixmap(&pixmap, pt);
                    if invert_after_draw {
                        fb.invert_region(&(pixmap.rect() + pt));
                    }
                }
            }

            match self.info.status() {
                Status::New => {
                    let x = self.rect.min.x;
                    let size = cover_height / 8;
                    let points = [
                        pt!(x, self.rect.min.y),
                        pt!(x + size, self.rect.min.y),
                        pt!(x, self.rect.min.y + size),
                    ];
                    fb.draw_triangle(&points, BLACK);
                }
                Status::Finished => {
                    let rect = rect![
                        self.rect.max.x - (self.rect.width() as i32) / 4,
                        self.rect.min.y,
                        self.rect.max.x - (self.rect.width() as i32) / 4 + cover_height / 10,
                        self.rect.min.y + cover_height + padding
                    ];
                    fb.draw_rectangle(&rect, GRAY10);
                }
                _ => {}
            }

            // Title and author area (bottom 1/4)
            let text_width = self.rect.width() as i32 - padding / 2;
            let text_x = self.rect.min.x;
            let text_y = self.rect.min.y + cover_height + padding + line_height;
            let text_y2 = text_y + line_height + x_height / 2;

            // Title
            let font = font_from_style(fonts, &MD_TITLE_SMALL, dpi);
            let mut plan = font.plan(&title, None, None);

            // If author is empty and title doesn't fit on one line
            if author.is_empty() && plan.width > text_width {
                // Split title into two lines
                let (index, usable_width) = font.cut_point(&plan, text_width);
                let mut plan2 = plan.split_off(index, usable_width);
                font.crop_right(&mut plan, text_width);

                // Render first line
                let dx = (self.rect.width() as i32 - plan.width) / 2;
                let pt = pt!(text_x + dx, text_y);
                font.render(fb, scheme[1], &plan, pt);

                // Crop and render second line
                font.trim_left(&mut plan2);
                font.crop_right(&mut plan2, text_width);
                let dx = (self.rect.width() as i32 - plan2.width) / 2;
                let pt = pt!(text_x + dx, text_y2);
                font.render(fb, scheme[1], &plan2, pt);
            } else {
                // single-line
                font.crop_right(&mut plan, text_width);
                let dx = (self.rect.width() as i32 - plan.width) / 2;
                let pt = pt!(text_x + dx, text_y);
                font.render(fb, scheme[1], &plan, pt);
            }

            let progress_height = scale_by_dpi(PROGRESS_HEIGHT, dpi) as i32;
            let progress_y = self.rect.max.y - progress_height - x_height;

            // Author
            if !author.is_empty() {
                let font = font_from_style(fonts, &MD_AUTHOR_SMALL, dpi);
                let mut plan = font.plan(author, Some(text_width), None);
                font.crop_right(&mut plan, text_width);
                let dx = (self.rect.width() as i32 - plan.width) / 2;
                let pt = pt!(text_x + dx, text_y2);
                font.render(fb, scheme[1], &plan, pt);
            }

            if text_y2 + x_height >= progress_y {
                // no room for progress bar
                return;
            }

            // Progress bar
            if let Status::Reading(progress) = self.info.status() {
                if self.info.reader.is_some() {
                    let progress_width = self.rect.width() as i32 - padding - 2 * line_height;
                    let progress_x = self.rect.min.x + padding;
                    // Fixed length, whatever the book's size: every bar reads the same.
                    let pages_size = progress_width / 2;
                    let curr_size = ((progress * pages_size as f32) as i32).max(2);

                    fb.draw_rounded_rectangle_with_border(
                        &rect![
                            pt!(progress_x, progress_y),
                            pt!(progress_x + pages_size, progress_y + progress_height)
                        ],
                        &CornerSpec::Uniform(2),
                        &BorderSpec {
                            thickness: 0,
                            color: GRAY10,
                        },
                        &|x, _| {
                            if x < progress_x + curr_size {
                                GRAY02
                            } else {
                                GRAY10
                            }
                        },
                    );

                    // Progress percentage
                    let font = font_from_style(fonts, &MD_SIZE, dpi);
                    let plan = font.plan(&format!("{:.0}%", progress * 100.0), None, None);
                    let pt = pt!(
                        progress_x + pages_size + scale_by_dpi(PROGRESS_GAP, dpi) as i32,
                        progress_y + x_height / 2
                    );
                    font.render(fb, scheme[1], &plan, pt);
                }
            }
            return;
        }

        // list view

        let (x_height, padding, baseline) = {
            let font = font_from_style(fonts, &MD_TITLE, dpi);
            let x_height = font.x_heights.0 as i32;
            (
                x_height,
                font.em() as i32,
                (self.rect.height() as i32 - 2 * x_height) / 3 + scale_by_dpi(6.0, dpi) as i32,
            )
        };

        let (small_half_padding, _big_half_padding) = halves(padding);
        let third_width = 6 * x_height;
        let second_width = scale_by_dpi(25.0, dpi) as i32; // x_height / 3;
        let first_width = self.rect.width() as i32 - second_width - third_width;
        let mut width = first_width - padding - small_half_padding;
        let mut start_x = self.rect.min.x + padding;

        // Preview

        if let Some(preview_path) = self.preview_path.as_ref() {
            let th = self.rect.height() as i32 - x_height;
            let tw = 3 * th / 4;
            if let Some(pixmap) = preview::load(
                preview_path,
                tw,
                th,
                CURRENT_DEVICE.color_samples(),
                1.0,
                inverted_preview,
                self.cover_image_cache_size,
            ) {
                let dx = (tw - pixmap.width as i32) / 2;
                let dy = (th - pixmap.height as i32) / 2;
                let pt = pt!(
                    self.rect.min.x + padding + dx,
                    self.rect.min.y + x_height / 2 + dy
                );
                fb.draw_pixmap(&pixmap, pt);
                if invert_after_draw {
                    fb.invert_region(&(pixmap.rect() + pt));
                }
            }

            width -= tw + padding;
            start_x += tw + padding;
        }

        let author_width = {
            let font = font_from_style(fonts, &MD_AUTHOR, dpi);
            let plan = font.plan(author, Some(width), None);
            plan.width
        };
        let mut author_x = start_x;
        let mut title_lines = 1;

        // Title
        {
            let font = font_from_style(fonts, &MD_TITLE, dpi);
            let mut plan = font.plan(&title, None, None);

            if plan.width > width {
                let available = width - author_width;
                if available > 3 * padding {
                    let (index, usable_width) = font.cut_point(&plan, width);
                    let leftover = plan.width - usable_width;
                    if leftover > 2 * padding {
                        let mut plan2 = plan.split_off(index, usable_width);
                        let max_width = available - if author_width > 0 { padding } else { 0 };
                        font.trim_left(&mut plan2);
                        font.crop_right(&mut plan2, max_width);
                        author_x += plan2.width + padding;
                        let pt = pt!(start_x, self.rect.max.y - baseline - x_height / 2);
                        font.render(fb, scheme[1], &plan2, pt);
                        title_lines += 1;
                    } else {
                        font.crop_right(&mut plan, width);
                    }
                } else {
                    font.crop_right(&mut plan, width);
                }
            }

            let mut dy = if author_width == 0 && title_lines == 1 {
                (self.rect.height() as i32 - x_height) / 2 + x_height
            } else {
                baseline + x_height
            };

            if title_lines == 1 {
                dy -= scale_by_dpi(2.5, dpi) as i32
            }
            let pt = pt!(start_x, self.rect.min.y + dy - x_height / 2);
            font.render(fb, scheme[1], &plan, pt);
        }

        // Author
        {
            let font = font_from_style(fonts, &MD_AUTHOR, dpi);
            let plan = font.plan(author, Some(width), None);
            let dy = if title_lines == 1 {
                scale_by_dpi(3.5, dpi) as i32
            } else {
                -scale_by_dpi(1.0, dpi) as i32
            };
            let pt = pt!(author_x, self.rect.max.y - baseline - x_height / 2 + dy);
            font.render(fb, scheme[1], &plan, pt);
        }

        match self.info.status() {
            // draw circle to indicate new or finished status
            Status::New | Status::Finished => {
                let circle_height = scale_by_dpi(17.0, dpi) as i32;
                let thickness = scale_by_dpi(THICKNESS_SMALL, dpi) as u16;
                let (small_radius, big_radius) = halves(circle_height);
                let center_x;
                let color;
                if matches!(self.info.status(), Status::New) {
                    center_x = start_x - padding / 2;
                    color = BLACK;
                } else {
                    center_x = self.rect.min.x + first_width + second_width / 2;
                    color = GRAY08;
                };
                let center = pt!(center_x, self.rect.min.y + self.rect.height() as i32 / 2);
                fb.draw_rounded_rectangle_with_border(
                    &rect![
                        center - pt!(small_radius, small_radius),
                        center + pt!(big_radius, big_radius)
                    ],
                    &CornerSpec::Uniform(small_radius),
                    &BorderSpec { thickness, color },
                    &color,
                );
            }
            // draw progress bar and percentage
            Status::Reading(progress) => {
                if self.info.reader.is_some() {
                    let progress_height = scale_by_dpi(PROGRESS_HEIGHT, dpi) as i32;
                    // Fixed length, whatever the book's size: every bar reads the same.
                    let pages_size = width / 3;
                    let curr_size = start_x + ((progress * pages_size as f32) as i32).max(2);
                    let start_y = self.rect.max.y - progress_height - x_height / 2;
                    fb.draw_rounded_rectangle_with_border(
                        &rect![
                            pt!(start_x, start_y),
                            pt!(start_x + pages_size, start_y + progress_height)
                        ],
                        &CornerSpec::Uniform(2),
                        &BorderSpec {
                            thickness: 0,
                            color: GRAY10,
                        },
                        &|x, _| if x < curr_size { GRAY02 } else { GRAY10 },
                    );

                    let font = font_from_style(fonts, &MD_SIZE, dpi);
                    let plan = font.plan(&format!("{:.0}%", progress * 100.0), None, None);
                    let pt = pt!(
                        start_x + pages_size.min(width) + scale_by_dpi(PROGRESS_GAP, dpi) as i32, //self.rect.max.x - padding - plan.width,
                        start_y + x_height / 2
                    );
                    font.render(fb, scheme[1], &plan, pt);
                }
            }
        }

        // year

        // some books set year as 0101 when undefined
        let year_is_blank = self.info.year.is_empty() || self.info.year == "0101";
        if !year_is_blank {
            let font = font_from_style(fonts, &MD_YEAR, dpi);
            let plan = font.plan(&self.info.year, None, None);
            let pt = pt!(
                self.rect.max.x - padding - plan.width,
                self.rect.min.y + 6 * x_height / 3
            );
            font.render(fb, scheme[1], &plan, pt);
        }
        // File kind
        {
            let font = font_from_style(fonts, &MD_KIND, dpi);
            let mut plan = font.plan(&kind, None, None);
            let letter_spacing = scale_by_dpi(3.0, dpi) as i32;
            plan.space_out(letter_spacing);
            let pt = pt!(
                self.rect.max.x - padding - plan.width,
                self.rect.min.y + (if year_is_blank { 8 } else { 12 }) * x_height / 3
            );
            font.render(fb, scheme[1], &plan, pt);
        }

        // File size
        {
            let size = file_info.size.human_size();
            let font = font_from_style(fonts, &MD_SIZE, dpi);
            let plan = font.plan(&size, None, None);
            let pt = pt!(
                self.rect.max.x - padding - plan.width,
                self.rect.min.y + (if year_is_blank { 13 } else { 17 }) * x_height / 3
            );
            font.render(fb, scheme[1], &plan, pt);
        }
    }

    fn rect(&self) -> &Rectangle {
        &self.rect
    }

    fn rect_mut(&mut self) -> &mut Rectangle {
        &mut self.rect
    }

    fn children(&self) -> &Vec<Box<dyn View>> {
        &self.children
    }

    fn children_mut(&mut self) -> &mut Vec<Box<dyn View>> {
        &mut self.children
    }

    fn id(&self) -> Id {
        self.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framebuffer::Pixmap;
    use crate::metadata::ReaderInfo;
    use crate::view::intermission::tests::context;

    #[test]
    fn a_book_left_at_its_start_is_listed_as_a_new_one() {
        let dir = crate::reader_hub::test_support::TempDir::new("row-at-start");
        let mut context = context(&dir);
        let mut drawn = |reader: Option<ReaderInfo>| {
            let info = Info {
                reader,
                ..Info::default()
            };
            let rect = rect![0, 0, 600, 200];
            let book = Book::new(
                rect,
                info,
                0,
                FirstColumn::TitleAndAuthor,
                false,
                None,
                1.0,
                0,
            );
            let mut fb = Pixmap::new(600, 200, 1);
            book.render(&mut fb, rect, &mut context.fonts);
            fb.data
        };
        let opened = drawn(Some(ReaderInfo {
            at_start: true,
            ..ReaderInfo::default()
        }));
        assert!(opened == drawn(None), "not drawn as a new book");
    }

    #[test]
    fn an_article_shows_its_site_under_its_title_even_with_an_author() {
        let info = Info {
            title: "Title".to_string(),
            author: "Author".to_string(),
            site: "example.org".to_string(),
            ..Info::default()
        };
        let column = FirstColumn::TitleAndAuthor;
        let book = Book::new(Rectangle::default(), info, 0, column, false, None, 1.0, 0);
        assert_eq!(book.heading(), ("Title".to_string(), "example.org"));
    }

    /// Rows from one too narrow for the title to one it fits on a single line of.
    #[test]
    fn a_title_on_two_lines_keeps_its_number_in_the_series() {
        let dir = crate::reader_hub::test_support::TempDir::new("row-series-number");
        let mut context = context(&dir);
        let mut drawn = |width: u32, number: &str| {
            let info = Info {
                title: "La Huitième Couleur".to_string(),
                author: "Terry Pratchett".to_string(),
                series: "Cycle de Rincevent".to_string(),
                number: number.to_string(),
                ..Info::default()
            };
            let rect = rect![0, 0, width as i32, 200];
            let column = FirstColumn::TitleAndAuthor;
            let book = Book::new(rect, info, 0, column, false, None, 1.0, 0);
            let mut fb = Pixmap::new(width, 200, 1);
            book.render(&mut fb, rect, &mut context.fonts);
            fb.data
        };
        let lost: Vec<u32> = (900..1500)
            .step_by(10)
            .filter(|&width| drawn(width, "1") == drawn(width, "2"))
            .collect();
        assert!(lost.is_empty(), "number not drawn at widths {lost:?}");
    }
}
