//! The Search screen: the search card, filters, pager, and the result list or
//! grid, plus the welcome, empty, error and loading states.

use super::theme::{icon, mix, p, Weight};
use super::widgets::*;
use super::*;

/// Part numbers offered on the empty screen.
const QUICK_SEARCHES: [&str; 6] = [
    "STM32F4",
    "NE555DR",
    "LM358",
    "ATmega328P",
    "ESP32",
    "1N4148",
];
/// Smallest width of a card in the grid.
const GRID_MIN_WIDTH: f32 = 272.0;
/// Fixed height of a grid card, so rows line up.
const GRID_CARD_HEIGHT: f32 = 336.0;
/// Width of the Download column of a list card.
const ACTIONS_WIDTH: f32 = 172.0;

impl LoaderApp {
    pub(super) fn ui_search_view(&mut self, ui: &mut egui::Ui) {
        if !self.first_run {
            self.ui_registration_banner(ui);
        }
        self.ui_search_card(ui);
        ui.add_space(14.0);
        self.ui_results(ui);
    }

    // ------------------------------------------------------ search card

    fn ui_search_card(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        card(
            ui,
            "search-card",
            false,
            egui::Margin::symmetric(18, 16),
            |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 142.0).max(240.0);
                    let id = egui::Id::unique("search-field");
                    let field = ui.add_sized(
                        Vec2::new(width, 46.0),
                        egui::TextEdit::singleline(&mut self.query)
                            .id(id)
                            .font(FontId::proportional(15.5))
                            .margin(egui::Margin {
                                left: 46,
                                right: 42,
                                top: 13,
                                bottom: 13,
                            })
                            .hint_text("Search part numbers: STM32F4, NE555DR, LM358"),
                    );
                    if self.focus_search {
                        field.request_focus();
                        self.focus_search = false;
                    }
                    let focus =
                        ui.ctx()
                            .animate_bool_with_time(id.with("focus"), field.has_focus(), 0.15);
                    ui.painter().text(
                        field.rect.left_center() + Vec2::new(24.0, 0.0),
                        egui::Align2::CENTER_CENTER,
                        icon::SEARCH,
                        FontId::proportional(19.0),
                        mix(pal.subtle, pal.accent_text, focus),
                    );
                    if !self.query.is_empty() {
                        let spot = egui::Rect::from_center_size(
                            field.rect.right_center() - Vec2::new(22.0, 0.0),
                            Vec2::splat(28.0),
                        );
                        if ui
                            .put(spot, ghost_button("").icon(icon::CLOSE).small())
                            .on_hover_text("Clear")
                            .clicked()
                        {
                            self.query.clear();
                            field.request_focus();
                        }
                    }
                    // A single-line TextEdit gives up focus when Enter is pressed,
                    // so has_focus() is already false by the time it is checked.
                    if field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        self.start_search();
                    }
                    let label = if self.searching {
                        "Searching"
                    } else {
                        "Search"
                    };
                    if ui
                        .add_enabled(
                            !self.searching,
                            primary_button(label)
                                .icon(icon::SEARCH)
                                .min_size(Vec2::new(130.0, 46.0)),
                        )
                        .clicked()
                    {
                        self.start_search();
                    }
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(small_muted("Manufacturer"));
                    self.ui_manufacturer_picker(ui);
                    ui.add_space(6.0);
                    ui.label(small_muted("Sort"));
                    egui::ComboBox::from_id_salt("sort")
                        .selected_text(self.sort.label())
                        .show_ui(ui, |ui| {
                            for option in Sort::ALL {
                                ui.selectable_value(&mut self.sort, option, option.label());
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let current = usize::from(self.grid_view);
                        if let Some(chosen) =
                            segmented(ui, &[(icon::LIST, "List"), (icon::GRID, "Grid")], current)
                        {
                            self.grid_view = chosen == 1;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    for option in [
                        Filter::All,
                        Filter::ECad,
                        Filter::Models3d,
                        Filter::Complete,
                    ] {
                        if chip(ui, option.label(), self.filter == option).clicked() {
                            self.filter = option;
                        }
                    }
                    ui.add_space(6.0);
                    ui.add_sized(
                        Vec2::new(210.0, 30.0),
                        egui::TextEdit::singleline(&mut self.text_filter)
                            .margin(egui::Margin::symmetric(12, 6))
                            .hint_text("Filter this page"),
                    );
                });
            },
        );
    }

    /// The site's "Filter by Manufacturer" list. Picking one reloads page 1.
    fn ui_manufacturer_picker(&mut self, ui: &mut egui::Ui) {
        let shown = if self.manufacturer.is_empty() {
            "All manufacturers".to_string()
        } else {
            self.manufacturer.clone()
        };
        let mut chosen: Option<String> = None;
        ui.add_enabled_ui(!self.searching && !self.last_term.is_empty(), |ui| {
            egui::ComboBox::from_id_salt("manufacturer")
                .width(250.0)
                // The popup holds a text box; the default closes on any click inside.
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.manufacturer_filter)
                            .hint_text("Type to filter"),
                    );
                    let needle = self.manufacturer_filter.trim().to_ascii_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(280.0)
                        .show(ui, |ui| {
                            if needle.is_empty()
                                && ui
                                    .selectable_label(
                                        self.manufacturer.is_empty(),
                                        "All manufacturers",
                                    )
                                    .clicked()
                            {
                                chosen = Some(String::new());
                                ui.close();
                            }
                            for name in &self.manufacturers {
                                if !needle.is_empty()
                                    && !name.to_ascii_lowercase().contains(&needle)
                                {
                                    continue;
                                }
                                if ui
                                    .selectable_label(*name == self.manufacturer, name)
                                    .clicked()
                                {
                                    chosen = Some(name.clone());
                                    ui.close();
                                }
                            }
                        });
                });
        });
        if let Some(name) = chosen {
            self.manufacturer = name;
            self.load_page(1);
        }
    }

    // ---------------------------------------------------------- results

    fn ui_results(&mut self, ui: &mut egui::Ui) {
        if self.searching {
            self.ui_skeleton_results(ui);
            return;
        }
        if let Some(error) = self.search_error.clone() {
            self.ui_search_error(ui, &error);
            return;
        }
        if self.rows.is_empty() {
            if self.last_term.is_empty() {
                if self.first_run {
                    self.ui_welcome(ui);
                } else {
                    self.ui_start_screen(ui);
                }
            } else {
                self.ui_no_results(ui);
            }
            return;
        }

        self.ui_pager(ui);
        ui.add_space(8.0);
        let visible = self.visible_rows();
        let now = ui.input(|input| input.time);
        let mut animating = false;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if visible.is_empty() {
                    empty_state(
                        ui,
                        icon::FUNNEL,
                        "Nothing matches these filters",
                        "Clear the filter box or choose a different set to see the other parts on this page.",
                    );
                    return;
                }
                if self.grid_view {
                    let gap = 14.0;
                    let available = ui.available_width();
                    let columns = (((available + gap) / (GRID_MIN_WIDTH + gap)).floor() as usize).max(1);
                    let width = (available - gap * (columns as f32 - 1.0)) / columns as f32;
                    for (row_number, chunk) in visible.chunks(columns).enumerate() {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (column, &index) in chunk.iter().enumerate() {
                                let rank = row_number * columns + column;
                                let age = now - self.results_at - rank as f64 * 0.03;
                                animating |= age < 0.3;
                                ui.allocate_ui_with_layout(
                                    Vec2::new(width, GRID_CARD_HEIGHT),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        ui.set_opacity(fade_in(age, 0.28));
                                        self.ui_grid_card(ui, index, width);
                                    },
                                );
                            }
                        });
                        ui.add_space(gap - 8.0);
                    }
                } else {
                    for (rank, &index) in visible.iter().enumerate() {
                        let age = now - self.results_at - rank as f64 * 0.035;
                        animating |= age < 0.3;
                        ui.scope(|ui| {
                            ui.set_opacity(fade_in(age, 0.28));
                            self.ui_result_card(ui, index);
                        });
                    }
                }
                ui.add_space(8.0);
            });
        if animating {
            ui.ctx().request_repaint();
        }
    }

    /// Indices of the rows that pass the filters, in the chosen order.
    fn visible_rows(&self) -> Vec<usize> {
        let needle = self.text_filter.trim().to_ascii_lowercase();
        let mut visible: Vec<usize> = (0..self.rows.len())
            .filter(|&index| {
                let result = &self.rows[index].result;
                if !self.filter.matches(result) {
                    return false;
                }
                needle.is_empty()
                    || format!(
                        "{} {} {} {}",
                        result.part_number, result.manufacturer, result.description, result.package
                    )
                    .to_ascii_lowercase()
                    .contains(&needle)
            })
            .collect();
        match self.sort {
            Sort::Relevance => {}
            Sort::PartNumber => visible
                .sort_by_cached_key(|&i| self.rows[i].result.part_number.to_ascii_lowercase()),
            Sort::Manufacturer => visible
                .sort_by_cached_key(|&i| self.rows[i].result.manufacturer.to_ascii_lowercase()),
            Sort::Package => {
                visible.sort_by_cached_key(|&i| self.rows[i].result.package.to_ascii_lowercase())
            }
            Sort::ModelsFirst => visible.sort_by_key(|&i| {
                let result = &self.rows[i].result;
                std::cmp::Reverse(result.ecad_model as u8 + result.model3d as u8)
            }),
        }
        visible
    }

    /// Total, current page and the page controls.
    fn ui_pager(&mut self, ui: &mut egui::Ui) {
        let mut go_to: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.label(heading(
                format!("{} results", format_count(self.total)),
                16.0,
            ));
            ui.label(small_muted(format!(
                "showing {} of {} on this page",
                self.visible_rows().len(),
                self.rows.len()
            )));
            if self.pages > 1 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let idle = !self.searching;
                    let (page, pages) = (self.page, self.pages);
                    let button =
                        |ui: &mut egui::Ui, glyph: &'static str, tip: &str, enabled: bool| {
                            ui.add_enabled(enabled, secondary_button("").icon(glyph).small())
                                .on_hover_text(tip)
                                .clicked()
                        };
                    if button(
                        ui,
                        icon::CARET_DOUBLE_RIGHT,
                        "Last page",
                        idle && page < pages,
                    ) {
                        go_to = Some(pages);
                    }
                    if button(
                        ui,
                        icon::CARET_RIGHT,
                        "Next page (Alt+Right)",
                        idle && page < pages,
                    ) {
                        go_to = Some(page + 1);
                    }
                    ui.label(muted(format!("Page {} of {}", page, pages)));
                    if button(
                        ui,
                        icon::CARET_LEFT,
                        "Previous page (Alt+Left)",
                        idle && page > 1,
                    ) {
                        go_to = Some(page - 1);
                    }
                    if button(ui, icon::CARET_DOUBLE_LEFT, "First page", idle && page > 1) {
                        go_to = Some(1);
                    }
                });
            }
        });
        if self.total > self.pages * SEARCH_PAGE_SIZE {
            ui.label(small_muted(format!(
                "The website serves only the first {} matches; pick a manufacturer or refine the search to narrow it.",
                format_count(self.pages * SEARCH_PAGE_SIZE)
            )));
        }
        if let Some(page) = go_to {
            self.load_page(page);
        }
    }

    // ------------------------------------------------------------ cards

    fn ui_result_card(&mut self, ui: &mut egui::Ui, index: usize) {
        let pal = p();
        let result = self.rows[index].result.clone();
        let (render, footprint, loading) = self.thumb_state(&result);
        let state = self.rows[index].state.clone();
        let in_library = self.in_library(&result.part_number);
        let mut open = false;
        let mut action = ResultAction::None;

        card(
            ui,
            ("result", &result.uid),
            true,
            egui::Margin::same(14),
            |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    if thumb_tile(
                        ui,
                        render.as_ref(),
                        pal.tile,
                        loading,
                        icon::CUBE,
                        "3D model",
                        Vec2::splat(THUMB),
                    )
                    .clicked()
                    {
                        open = true;
                    }
                    if thumb_tile(
                        ui,
                        footprint.as_ref(),
                        Color32::WHITE,
                        loading,
                        icon::CIRCUIT,
                        "Footprint",
                        Vec2::splat(THUMB),
                    )
                    .clicked()
                    {
                        open = true;
                    }
                    ui.add_space(6.0);
                    let text_width = (ui.available_width() - ACTIONS_WIDTH - 16.0).max(180.0);
                    ui.vertical(|ui| {
                        ui.set_width(text_width);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            let title = ui.add(
                                egui::Label::new(heading(&result.part_number, 16.5))
                                    .sense(egui::Sense::click()),
                            );
                            if title
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                open = true;
                            }
                            if in_library {
                                pill(ui, "In library", pal.accent_text, pal.accent_soft);
                            }
                        });
                        let meta = if result.package.is_empty() {
                            result.manufacturer.clone()
                        } else {
                            format!("{}  ·  {}", result.manufacturer, result.package)
                        };
                        ui.label(RichText::new(meta).size(12.5).semibold().color(pal.muted));
                        if !result.description.is_empty() {
                            clamped_label(ui, &result.description, 13.0, pal.muted, 2);
                        }
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            badge(ui, icon::CHIP, "Symbol", result.ecad_model);
                            badge(ui, icon::CIRCUIT, "Footprint", result.ecad_model);
                            badge(ui, icon::CUBE, "3D model", result.model3d);
                        });
                        if let RowState::Failed(message) = &state {
                            ui.label(RichText::new(message).size(12.5).color(pal.error));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ACTIONS_WIDTH);
                            ui.spacing_mut().item_spacing.y = 6.0;
                            action = result_actions(ui, &result, &state, in_library, ACTIONS_WIDTH);
                            if ui
                                .add(
                                    ghost_button("Details")
                                        .icon(icon::CARET_RIGHT)
                                        .small()
                                        .min_size(Vec2::new(ACTIONS_WIDTH, 28.0)),
                                )
                                .clicked()
                            {
                                open = true;
                            }
                        });
                    });
                });
            },
        );
        ui.add_space(10.0);
        self.finish_result(index, open, action);
    }

    fn ui_grid_card(&mut self, ui: &mut egui::Ui, index: usize, width: f32) {
        let pal = p();
        let result = self.rows[index].result.clone();
        let (render, footprint, loading) = self.thumb_state(&result);
        let state = self.rows[index].state.clone();
        let in_library = self.in_library(&result.part_number);
        let mut open = false;
        let mut action = ResultAction::None;
        let inner = width - 30.0;

        card(
            ui,
            ("result", &result.uid),
            true,
            egui::Margin::same(14),
            |ui| {
                ui.set_width(inner);
                ui.set_min_height(GRID_CARD_HEIGHT - 30.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let big = Vec2::new(inner * 0.62 - 4.0, 112.0);
                    let small = Vec2::new(inner * 0.38 - 4.0, 112.0);
                    if thumb_tile(
                        ui,
                        render.as_ref(),
                        pal.tile,
                        loading,
                        icon::CUBE,
                        "3D model",
                        big,
                    )
                    .clicked()
                    {
                        open = true;
                    }
                    if thumb_tile(
                        ui,
                        footprint.as_ref(),
                        Color32::WHITE,
                        loading,
                        icon::CIRCUIT,
                        "Footprint",
                        small,
                    )
                    .clicked()
                    {
                        open = true;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let title = ui.add(
                        egui::Label::new(heading(&result.part_number, 16.0))
                            .truncate()
                            .sense(egui::Sense::click()),
                    );
                    if title
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open = true;
                    }
                });
                let meta = if result.package.is_empty() {
                    result.manufacturer.clone()
                } else {
                    format!("{}  ·  {}", result.manufacturer, result.package)
                };
                ui.add(
                    egui::Label::new(RichText::new(meta).size(12.5).semibold().color(pal.muted))
                        .truncate(),
                );
                clamped_label(ui, &result.description, 13.0, pal.muted, 2);
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    badge(ui, icon::CHIP, "Symbol", result.ecad_model);
                    badge(ui, icon::CIRCUIT, "Footprint", result.ecad_model);
                    badge(ui, icon::CUBE, "3D", result.model3d);
                });
                if in_library {
                    pill(ui, "In library", pal.accent_text, pal.accent_soft);
                }
                if let RowState::Failed(message) = &state {
                    ui.label(
                        RichText::new(clip_text(message, 70))
                            .size(12.0)
                            .color(pal.error),
                    );
                }
                ui.add_space(4.0);
                action = result_actions(ui, &result, &state, in_library, inner);
            },
        );
        self.finish_result(index, open, action);
    }

    fn finish_result(&mut self, index: usize, open: bool, action: ResultAction) {
        match action {
            ResultAction::Download => self.start_download(index),
            ResultAction::ShowFolder => open_folder(&self.current_settings().library_dir()),
            ResultAction::None => {}
        }
        if open {
            self.open_detail(index);
        }
    }

    /// The 3D render and footprint picture of a result, and whether they are
    /// still on their way.
    fn thumb_state(
        &self,
        result: &SearchResult,
    ) -> (
        Option<egui::TextureHandle>,
        Option<egui::TextureHandle>,
        bool,
    ) {
        let has_picture = !result.samac_id.is_empty() || result.ecad_model || result.model3d;
        match self.thumbs.get(&result.uid) {
            Some(thumb) => (thumb.render.clone(), thumb.footprint.clone(), false),
            None => (None, None, has_picture),
        }
    }

    pub(super) fn in_library(&self, part_number: &str) -> bool {
        self.library_names
            .contains(&part_number.to_ascii_lowercase())
    }

    // ----------------------------------------------------------- states

    /// Placeholder cards shown while a search is running.
    fn ui_skeleton_results(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            skeleton(ui, Vec2::new(150.0, 20.0), 6);
            ring(ui, 16.0, p().accent);
            ui.label(small_muted(format!("Searching for {}", self.last_term)));
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for _ in 0..5 {
                    let skeleton_id = ui.next_auto_id();
                    card(
                        ui,
                        ("skeleton", skeleton_id),
                        false,
                        egui::Margin::same(14),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                skeleton(ui, Vec2::splat(THUMB), 10);
                                skeleton(ui, Vec2::splat(THUMB), 10);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 9.0;
                                    skeleton(ui, Vec2::new(190.0, 18.0), 6);
                                    skeleton(ui, Vec2::new(130.0, 12.0), 5);
                                    skeleton(ui, Vec2::new(340.0, 12.0), 5);
                                    skeleton(ui, Vec2::new(250.0, 22.0), 8);
                                });
                            });
                        },
                    );
                    ui.add_space(10.0);
                }
            });
    }

    fn ui_search_error(&mut self, ui: &mut egui::Ui, error: &str) {
        let pal = p();
        let mut retry = false;
        let mut show_log = false;
        ui.vertical_centered(|ui| {
            ui.add_space(36.0);
            bubble(ui, icon::WARNING_CIRCLE, 68.0, pal.error, pal.error_soft);
            ui.add_space(6.0);
            ui.label(heading("The search did not work", 18.0));
            ui.scope(|ui| {
                ui.set_max_width(460.0);
                ui.label(muted(error));
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let width = 2.0 * 124.0 + ui.spacing().item_spacing.x;
                ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                if ui
                    .add(
                        primary_button("Try again")
                            .icon(icon::RETRY)
                            .min_size(Vec2::new(124.0, 36.0)),
                    )
                    .clicked()
                {
                    retry = true;
                }
                if ui
                    .add(
                        secondary_button("Show log")
                            .icon(icon::TERMINAL)
                            .min_size(Vec2::new(124.0, 36.0)),
                    )
                    .clicked()
                {
                    show_log = true;
                }
            });
        });
        if retry {
            self.load_page(self.page.max(1));
        }
        if show_log {
            self.log_open = true;
        }
    }

    fn ui_no_results(&mut self, ui: &mut egui::Ui) {
        empty_state(
            ui,
            icon::FILE_SEARCH,
            &format!("No parts found for {}", self.last_term),
            "Try a shorter term, check the spelling, or pick another manufacturer.",
        );
        if !self.manufacturer.is_empty() {
            ui.vertical_centered(|ui| {
                if ui.add(secondary_button("Show all manufacturers")).clicked() {
                    self.manufacturer.clear();
                    self.load_page(1);
                }
            });
        }
    }

    /// The empty Search screen: a nudge and a few popular parts to try.
    fn ui_start_screen(&mut self, ui: &mut egui::Ui) {
        empty_state(
            ui,
            icon::SEARCH,
            "Find a part",
            "Type a part number or a family above and press Enter. You will see the symbol, footprint and 3D model before anything is saved.",
        );
        let mut pick: Option<&str> = None;
        ui.vertical_centered(|ui| {
            ui.label(small_muted("Try one of these"));
            ui.add_space(2.0);
            ui.allocate_ui_with_layout(
                Vec2::new(560.0, 80.0),
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for name in QUICK_SEARCHES {
                        if chip(ui, name, false).clicked() {
                            pick = Some(name);
                        }
                    }
                },
            );
        });
        if let Some(name) = pick {
            self.query = name.to_string();
            self.start_search();
        }
    }

    /// First launch: what libdock does and the first thing to do.
    fn ui_welcome(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let mut choose = false;
        let mut skip = false;
        card(
            ui,
            "welcome",
            false,
            egui::Margin::symmetric(28, 26),
            |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(72.0), egui::Sense::hover());
                paint_logo(ui.painter(), rect);
                ui.add_space(8.0);
                ui.label(heading("Welcome to libdock", 26.0));
                ui.scope(|ui| {
                    ui.set_max_width(480.0);
                    ui.label(muted(
                        "Find a part, preview its footprint and 3D model, and dock it into your KiCad library in one click.",
                    ));
                });
            });
                ui.add_space(18.0);
                ui.columns(3, |columns| {
                    let steps = [
                        (
                            icon::SETTINGS,
                            "1  Choose a library",
                            "One shared library for every project, or one inside a single project.",
                        ),
                        (
                            icon::SEARCH,
                            "2  Search",
                            "Look up a part number or a family and filter by manufacturer.",
                        ),
                        (
                            icon::DOWNLOAD,
                            "3  Download",
                            "Symbol, footprint and 3D model are added to KiCad together.",
                        ),
                    ];
                    for (column, (glyph, title, body)) in columns.iter_mut().zip(steps) {
                        column.vertical(|ui| {
                            bubble(ui, glyph, 40.0, pal.accent_text, pal.accent_soft);
                            ui.add_space(2.0);
                            ui.label(RichText::new(title).semibold().color(pal.text));
                            ui.label(small_muted(body));
                        });
                    }
                });
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| {
                        let width = 250.0 + 120.0 + ui.spacing().item_spacing.x;
                        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                        if ui
                            .add(
                                primary_button("Choose where parts are saved")
                                    .icon(icon::FOLDER)
                                    .min_size(Vec2::new(250.0, 40.0)),
                            )
                            .clicked()
                        {
                            choose = true;
                        }
                        if ui
                            .add(ghost_button("Skip for now").min_size(Vec2::new(120.0, 40.0)))
                            .clicked()
                        {
                            skip = true;
                        }
                    });
                });
            },
        );
        if choose {
            self.first_run = false;
            self.go(View::Settings);
        }
        if skip {
            self.first_run = false;
        }
    }
}

enum ResultAction {
    None,
    Download,
    ShowFolder,
}

/// The state-dependent controls of a result: Download, progress, imported.
fn result_actions(
    ui: &mut egui::Ui,
    result: &SearchResult,
    state: &RowState,
    in_library: bool,
    width: f32,
) -> ResultAction {
    let pal = p();
    let can_download = result.ecad_model || result.model3d;
    let mut action = ResultAction::None;
    let size = Vec2::new(width, 36.0);
    match state {
        RowState::Downloading => {
            ui.horizontal(|ui| {
                ring(ui, 20.0, pal.accent);
                ui.add_enabled(
                    false,
                    primary_button("Importing").min_size(Vec2::new(width - 28.0, 36.0)),
                );
            });
        }
        RowState::Done => {
            ui.horizontal(|ui| {
                pill(
                    ui,
                    &format!("{}  Imported to KiCad", icon::CHECK),
                    pal.success,
                    pal.success_soft,
                );
            });
            if ui
                .add(
                    secondary_button("Show folder")
                        .icon(icon::FOLDER)
                        .small()
                        .min_size(Vec2::new(width, 28.0)),
                )
                .clicked()
            {
                action = ResultAction::ShowFolder;
            }
        }
        RowState::Failed(_) => {
            if ui
                .add(primary_button("Try again").icon(icon::RETRY).min_size(size))
                .clicked()
            {
                action = ResultAction::Download;
            }
        }
        RowState::Idle => {
            if !can_download {
                ui.add_enabled(false, secondary_button("No model").min_size(size));
            } else if in_library {
                if ui
                    .add(
                        secondary_button("Download again")
                            .icon(icon::DOWNLOAD)
                            .min_size(size),
                    )
                    .clicked()
                {
                    action = ResultAction::Download;
                }
            } else if ui
                .add(
                    primary_button("Download")
                        .icon(icon::DOWNLOAD)
                        .min_size(size),
                )
                .clicked()
            {
                action = ResultAction::Download;
            }
        }
    }
    action
}

/// A square preview tile; clicking it opens the detail view.
pub(super) fn thumb_tile(
    ui: &mut egui::Ui,
    texture: Option<&egui::TextureHandle>,
    background: Color32,
    loading: bool,
    glyph: &str,
    label: &str,
    size: Vec2,
) -> egui::Response {
    let pal = p();
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id.with("h"), response.hovered(), 0.12);
    let painter = ui.painter_at(rect);
    match texture {
        Some(texture) => {
            painter.rect_filled(rect, CornerRadius::same(10), background);
            let zoom = 1.0 + 0.05 * hover;
            let fit = (size.min_elem() - 10.0) / texture.size_vec2().max_elem() * zoom;
            let drawn = egui::Rect::from_center_size(rect.center(), texture.size_vec2() * fit);
            painter.image(
                texture.id(),
                drawn,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None if loading => {
            let phase = ((ui.input(|input| input.time) * 2.2).sin() * 0.5 + 0.5) as f32;
            painter.rect_filled(
                rect,
                CornerRadius::same(10),
                mix(pal.raised, pal.hover, phase),
            );
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        None => {
            painter.rect_filled(rect, CornerRadius::same(10), pal.raised);
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(26.0),
                pal.subtle,
            );
        }
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, mix(pal.border, pal.accent, hover)),
        egui::StrokeKind::Inside,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{} - click for details", label))
}
