//! Main view entry point — builds the top-level layout shell and delegates to
//! feature views for each region of the UI.
//!
//! Layout (when a repo is open):
//! ```text
//! ┌──────────────────────────────────────────┐
//! │  header toolbar                          │
//! ├────────┬─────────────────┬───────────────┤
//! │        │                 │               │
//! │ side-  │  commit log     │  diff viewer  │
//! │ bar    │                 │               │
//! │        │                 │               │
//! ├────────┴─────────────────┴───────────────┤
//! │  staging area (unstaged | staged | msg)  │
//! ├──────────────────────────────────────────┤
//! │  status bar                              │
//! └──────────────────────────────────────────┘
//! ```
//!
//! All vertical and horizontal dividers between panes are **draggable** — the
//! user can resize the sidebar, commit-log, diff-viewer, and staging area by
//! grabbing the thin divider lines and dragging.
//!
//! The outer-most widget is a `mouse_area` that captures `on_release` events
//! unconditionally, and `on_move` events **only while a drag is in progress**.
//! This avoids firing `PaneDragMove → update() → view()` on every cursor
//! movement when no resize drag is active.

use iced::widget::{Space, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Length};

use crate::features;
use crate::icons;
use crate::message::Message;
use crate::state::{DragTarget, DragTargetH, GitKraft, LayoutStyle};
use crate::theme;
use crate::theme::ThemeColors;
use crate::view_utils;
use crate::widgets;

impl GitKraft {
    /// Top-level view — called by the Iced runtime on every frame.
    pub fn view(&self) -> Element<'_, Message> {
        if self.hub.is_some() && !self.hub_hidden {
            return features::hub::view::view(self);
        }
        let c = self.colors();

        // ── Tab bar (always visible) ──────────────────────────────────────
        let tab_bar = widgets::tab_bar::view(self);
        let ai = self
            .show_ai_settings
            .then(|| widgets::ai_settings::view(self));

        if !self.has_repo() {
            // Show the tab bar above the welcome screen so users can
            // switch between tabs even when the active one has no repo.
            let welcome = features::repo::view::welcome_view(self);
            let tab = self.active_tab();
            // Error banner and status bar are shown even without a repo so
            // messages like "Settings opened in …" are always visible. The
            // banner gets a slot that is always present, so it coming or
            // going does not reset the welcome screen's widget state, such
            // as the recent repositories' scroll offset.
            let mut banner = column![].width(Length::Fill);
            if let Some(ref err) = tab.error_message {
                banner = banner.push(error_banner(err, &c));
            }
            let mut outer = column![tab_bar, banner, welcome];
            if tab.status_message.is_some() {
                outer = outer.push(status_bar_view(self));
            }
            let welcome_screen: Element<'_, Message> = container(outer)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::bg_style)
                .into();
            let about = self.show_about.then(|| widgets::about::view(self));
            return with_overlays(
                theme::backdrop(self.current_theme_index),
                welcome_screen,
                [ai, about],
            );
        }

        let tab = self.active_tab();

        // ── Header toolbar ────────────────────────────────────────────────
        let header = widgets::header::view(self);

        // ── Sidebar (branches + stash + remotes) ──────────────────────
        // ── Responsive layout: clamp pane sizes to the window ─────────
        let dims = self.layout();
        let (show_sidebar, sidebar_w, commit_w, staging_h) = (
            dims.show_sidebar,
            dims.sidebar_width,
            dims.commit_log_width,
            dims.staging_height,
        );

        // ── Diff viewer (fills all remaining horizontal space) ────────────
        let diff_panel_content: Element<'_, Message> = {
            let tab = self.active_tab();
            if tab.file_history_path.is_some() {
                features::diff::view::file_history_view(self)
            } else if tab.blame_path.is_some() {
                features::diff::view::blame_view(self)
            } else {
                features::diff::view::view(self)
            }
        };
        let diff_viewer = container(diff_panel_content)
            .width(Length::Fill)
            .height(Length::Fill);

        let ghd = self.layout_style == LayoutStyle::GitHubDesktop;
        // Sidebar and commit log column belong to the classic layout only.
        let (sidebar, commit_log): (Element<'_, Message>, Element<'_, Message>) = if ghd {
            (Space::new().into(), Space::new().into())
        } else {
            let sidebar: Element<'_, Message> = if show_sidebar || dims.overlay_sidebar {
                let branches = features::branches::view::view(self);
                let stash = features::stash::view::view(self);
                let remotes = features::remotes::view::view(self);

                let branches_divider =
                    widgets::divider::horizontal_divider(DragTargetH::SidebarBranchesBottom, &c);
                let stash_divider =
                    widgets::divider::horizontal_divider(DragTargetH::SidebarStashBottom, &c);

                // Three sections share the sidebar height using ratios.
                let branches_pct = (self.sidebar_branches_ratio * 100.0) as u16;
                let stash_pct = (self.sidebar_stash_ratio * 100.0) as u16;
                let remotes_pct = 100u16
                    .saturating_sub(branches_pct)
                    .saturating_sub(stash_pct)
                    .max(5);

                let sidebar_content = container(
                    column![
                        container(branches)
                            .width(Length::Fill)
                            .height(Length::FillPortion(branches_pct)),
                        branches_divider,
                        container(stash)
                            .width(Length::Fill)
                            .height(Length::FillPortion(stash_pct)),
                        stash_divider,
                        container(remotes)
                            .width(Length::Fill)
                            .height(Length::FillPortion(remotes_pct)),
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
                .width(Length::Fixed(sidebar_w))
                .height(Length::Fill)
                .style(theme::sidebar_style);

                let divider = widgets::divider::vertical_divider(DragTarget::SidebarRight, &c);

                row![sidebar_content, divider].height(Length::Fill).into()
            } else {
                Space::new().into()
            };

            // ── Commit log ────────────────────────────────────────────────────
            let commit_log_content = container(features::commits::view::view(self))
                .width(Length::Fixed(commit_w))
                .height(Length::Fill);

            let commit_divider = widgets::divider::vertical_divider(DragTarget::CommitLogRight, &c);

            let commit_log: Element<'_, Message> = row![commit_log_content, commit_divider]
                .height(Length::Fill)
                .into();
            (sidebar, commit_log)
        };

        // ── Middle row: sidebar | divider | commit log | divider | diff ───
        let middle: Element<'_, Message> = if ghd {
            features::github_layout::view::body(self, commit_w, diff_viewer.into())
        } else if dims.overlay_sidebar {
            let base = row![commit_log, diff_viewer]
                .height(Length::Fill)
                .width(Length::Fill);
            // Click outside the floating sidebar to close it.
            let scrim = mouse_area(
                container(Space::new().width(Length::Fill).height(Length::Fill))
                    .style(theme::backdrop_style),
            )
            .on_press(Message::ToggleSidebar);
            iced::widget::stack![base, scrim, sidebar]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            row![sidebar, commit_log, diff_viewer]
                .height(Length::Fill)
                .width(Length::Fill)
                .into()
        };

        // ── Horizontal divider between middle and staging ─────────────────
        let h_divider = widgets::divider::horizontal_divider(DragTargetH::StagingTop, &c);

        // ── Staging area ──────────────────────────────────────────────────
        let staging = container(features::staging::view::view(self))
            .width(Length::Fill)
            .height(Length::Fixed(staging_h));

        // ── Status bar ────────────────────────────────────────────────────
        let status_bar = status_bar_view(self);

        // ── Banners (error, confirmations) ────────────────────────────────
        // They share one column that is always present, so a banner coming
        // or going does not shift the panes below it in the widget tree,
        // which would reset their state (scroll offsets included).
        let mut banners = column![].width(Length::Fill);

        if let Some(ref err) = tab.error_message {
            banners = banners.push(error_banner(err, &c));
        }

        if let Some(ref path) = tab.pending_delete_file {
            let file_name = gitkraft_core::path_basename(path);
            banners = banners.push(delete_confirmation_banner(file_name, &c));
        }

        if !tab.pending_discard.is_empty() {
            banners = banners.push(discard_confirmation_banner(tab, &c));
        }

        if !tab.pending_untrack.is_empty() {
            banners = banners.push(untrack_banner(&tab.pending_untrack, &c));
        }

        let mut main_col = column![tab_bar, banners, header, middle]
            .width(Length::Fill)
            .height(Length::Fill);
        if !ghd {
            // The GitHub Desktop layout keeps changes and the commit box in its left column.
            main_col = main_col.push(h_divider).push(staging);
        }
        main_col = main_col.push(status_bar);

        let body = container(main_col)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::bg_style);

        // on_move is always active so cursor_pos stays current for context
        // menus.  Virtual scrolling keeps the per-frame rebuild cost low
        // (~66 commit rows instead of 500) so this is acceptable.
        let ma: Element<'_, Message> = mouse_area(body)
            .on_move(|p| Message::PaneDragMove(p.x, p.y))
            .on_release(Message::PaneDragEnd)
            .into();

        // ── Search overlay ────────────────────────────────────────────────
        let search = self.search_visible.then(|| search_overlay(self, &c));

        // ── Branch dropdown (GitHub Desktop layout) ─────────────────────
        let branch_popup = (ghd && self.branch_popup_open)
            .then(|| features::github_layout::view::branch_popup(self));

        // ── Context menu overlay ──────────────────────────────────
        let menu = self.active_tab().context_menu.is_some().then(|| {
            // Transparent full-screen backdrop — clicking it dismisses the menu.
            let backdrop = mouse_area(
                container(Space::new().width(Length::Fill).height(Length::Fill))
                    .style(theme::backdrop_style),
            )
            .on_press(Message::CloseContextMenu)
            .on_right_press(Message::CloseContextMenu);

            let (cx, cy) = self.active_tab().context_menu_pos;
            let menu_content = theme::shaped(context_menu_panel(self, &c), &c);

            let positioned = crate::widgets::bounded_popup::bounded_popup(
                menu_content,
                cx,
                cy,
                self.window_width,
                self.window_height,
            )
            .width(280.0)
            .max_height(500.0)
            .style(theme::context_menu_style)
            .build();

            iced::widget::stack![backdrop, positioned].into()
        });

        let sheet = self
            .branch_sheet_open
            .then(|| widgets::branch_sheet::overlay(self));
        let about = self.show_about.then(|| widgets::about::view(self));
        with_overlays(
            theme::backdrop(self.current_theme_index),
            ma,
            [search, branch_popup, menu, sheet, ai, about],
        )
    }
}

/// Layer the open `overlays` over `base`, and the theme's `backdrop` (the
/// Dodai family's gradient mesh) under it.
///
/// The result is always a stack holding the backdrop, `base` and then one
/// layer per overlay slot, with empty space standing in for a missing
/// backdrop or a closed overlay. iced keeps
/// widget state such as scroll offsets by position in the widget tree, so
/// wrapping `base` in a stack only while an overlay is open would rebuild all
/// state under it: opening a context menu would scroll every list to the top.
/// Fixed slots also keep one overlay's state when another opens or closes.
fn with_overlays<'a, const N: usize>(
    backdrop: Option<Element<'a, Message>>,
    base: Element<'a, Message>,
    overlays: [Option<Element<'a, Message>>; N],
) -> Element<'a, Message> {
    let backdrop = backdrop.unwrap_or_else(|| Space::new().into());
    let layers = [backdrop, base]
        .into_iter()
        .chain(
            overlays
                .into_iter()
                .map(|overlay| overlay.unwrap_or_else(|| Space::new().into())),
        )
        .collect();
    // `from_vec` keeps every layer; `push` would drop zero-sized ones.
    iced::widget::Stack::from_vec(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Render the status bar at the very bottom of the window.
fn status_bar_view(state: &GitKraft) -> Element<'_, Message> {
    let tab = state.active_tab();
    let c = state.colors();

    let status_text = if tab.is_loading {
        tab.status_message
            .as_deref()
            .unwrap_or("Loading…")
            .to_string()
    } else {
        tab.status_message.as_deref().unwrap_or("Ready").to_string()
    };

    let dims = state.layout();
    let status_label = container(
        text(status_text)
            .size(12)
            .color(c.text_secondary)
            .wrapping(iced::widget::text::Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true);

    let branch_info: Element<'_, Message> = if let Some(ref branch) = tab.current_branch {
        // A quiet icon and the branch name; a click opens the branch sheet.
        let icon = icon!(icons::GIT_BRANCH, 12, c.muted);
        let label = text(branch.as_str()).size(12).color(c.text_secondary);
        iced::widget::button(row![icon, Space::new().width(4), label].align_y(Alignment::Center))
            .padding([0, 4])
            .style(theme::ghost_button)
            .on_press(Message::ToggleBranchSheet)
            .into()
    } else {
        Space::new().into()
    };

    let repo_state_info: Element<'_, Message> = if let Some(ref info) = tab.repo_info {
        let state_str = format!("{}", info.state);
        if state_str != "Clean" {
            text(state_str).size(12).color(c.yellow).into()
        } else {
            Space::new().into()
        }
    } else {
        Space::new().into()
    };

    let changes_summary = {
        let unstaged_count = tab.unstaged_changes.len();
        let staged_count = tab.staged_changes.len();
        if unstaged_count > 0 || staged_count > 0 {
            text(format!("{unstaged_count} unstaged, {staged_count} staged"))
                .size(12)
                .color(c.muted)
        } else {
            text("Working tree clean").size(12).color(c.muted)
        }
    };

    let zoom_label: Element<'_, Message> = if (state.ui_scale - 1.0).abs() > 0.01 {
        text(format!("{}%", (state.ui_scale * 100.0).round() as u32))
            .size(11)
            .color(c.muted)
            .into()
    } else {
        Space::new().into()
    };

    // Drop lower-priority items as the window narrows; the message and the
    // branch stay.
    let mut bar = row![status_label].spacing(16);
    if !dims.tiny_toolbar {
        bar = bar.push(changes_summary);
    }
    if !dims.minimal_toolbar {
        bar = bar.push(zoom_label).push(repo_state_info);
    }
    bar = bar.push(branch_info);
    let bar = bar
        .align_y(Alignment::Center)
        .padding([4, 10])
        .width(Length::Fill);

    container(bar)
        .width(Length::Fill)
        .style(theme::header_style)
        .into()
}

/// Whether `path` is a file HEAD does not have (untracked or newly added):
/// discarding it deletes it.
fn is_new_file(tab: &crate::state::RepoTab, path: &str) -> bool {
    use gitkraft_core::FileStatus;
    tab.unstaged_changes
        .iter()
        .chain(&tab.staged_changes)
        .any(|e| {
            e.display_path() == path && matches!(e.status, FileStatus::Untracked | FileStatus::New)
        })
}

/// Question of the discard banner for the files `tab.pending_discard`,
/// naming the new files the discard deletes.
fn discard_question(tab: &crate::state::RepoTab) -> String {
    let paths = &tab.pending_discard;
    let new_files = paths.iter().filter(|p| is_new_file(tab, p)).count();
    let question = match paths.as_slice() {
        [one] if new_files == 1 => format!(
            "Delete the new file '{}'?",
            gitkraft_core::path_basename(one)
        ),
        [one] => format!(
            "Discard changes in '{}'?",
            gitkraft_core::path_basename(one)
        ),
        many if new_files == 0 => format!("Discard changes in {} files?", many.len()),
        many => format!(
            "Discard changes in {} files? {new_files} new file(s) among them will be deleted.",
            many.len()
        ),
    };
    format!("{question} This cannot be undone.")
}

/// "Discard changes in …?" confirmation (the changes cannot be recovered).
fn discard_confirmation_banner<'a>(
    tab: &crate::state::RepoTab,
    c: &ThemeColors,
) -> Element<'a, Message> {
    use iced::widget::{Space, button, row, text};

    let label = text(discard_question(tab)).size(13).color(c.text_primary);

    let confirm_btn = button(text("Discard").size(12).color(c.red))
        .padding([3, 12])
        .style(theme::toolbar_button)
        .on_press(Message::ConfirmDiscard);

    let cancel_btn = button(text("Cancel").size(12).color(c.text_secondary))
        .padding([3, 12])
        .style(theme::toolbar_button)
        .on_press(Message::CancelDiscard);

    let error_bg = c.error_bg;
    container(
        row![
            label,
            Space::new().width(12),
            confirm_btn,
            Space::new().width(6),
            cancel_btn
        ]
        .align_y(iced::Alignment::Center)
        .padding([6, 12]),
    )
    .width(Length::Fill)
    .style(move |_| iced::widget::container::Style {
        background: Some(iced::Background::Color(error_bg)),
        ..Default::default()
    })
    .into()
}

/// "Stop tracking?" offer after adding tracked files to `.gitignore`: git
/// keeps tracking them until they leave the index.
fn untrack_banner<'a>(paths: &[String], c: &ThemeColors) -> Element<'a, Message> {
    use iced::widget::{Space, button, row, text};

    let label = text(untrack_question(paths)).size(13).color(c.text_primary);

    let confirm_btn = button(text("Stop tracking").size(12).color(c.accent))
        .padding([3, 12])
        .style(theme::toolbar_button)
        .on_press(Message::ConfirmUntrack);

    let cancel_btn = button(text("Keep tracking").size(12).color(c.text_secondary))
        .padding([3, 12])
        .style(theme::toolbar_button)
        .on_press(Message::CancelUntrack);

    container(
        row![
            container(label).width(Length::Fill),
            Space::new().width(12),
            confirm_btn,
            Space::new().width(6),
            cancel_btn
        ]
        .align_y(iced::Alignment::Center)
        .padding([6, 12]),
    )
    .width(Length::Fill)
    .style(theme::header_style)
    .into()
}

/// Text of the "Stop tracking?" banner.
fn untrack_question(paths: &[String]) -> String {
    match paths {
        [one] => format!(
            "'{}' is tracked by git, so .gitignore does not hide it. Stop tracking it \
             (git rm --cached)? It stays on disk; the next commit removes it from the repository.",
            gitkraft_core::path_basename(one)
        ),
        _ => format!(
            "{} files are tracked by git, so .gitignore does not hide them. Stop tracking them \
             (git rm --cached)? They stay on disk; the next commit removes them from the repository.",
            paths.len()
        ),
    }
}

fn delete_confirmation_banner<'a>(file_name: &str, c: &ThemeColors) -> Element<'a, Message> {
    use iced::widget::{Space, button, row, text};

    let label = text(format!("Delete '{file_name}' permanently?"))
        .size(13)
        .color(c.text_primary);

    let confirm_btn = button(text("Delete").size(12).color(c.red))
        .padding([3, 12])
        .style(theme::toolbar_button)
        .on_press(Message::ConfirmDeleteFile);

    let cancel_btn = button(text("Cancel").size(12).color(c.text_secondary))
        .padding([3, 12])
        .style(theme::toolbar_button)
        .on_press(Message::CancelDeleteFile);

    container(
        row![
            label,
            Space::new().width(12),
            confirm_btn,
            Space::new().width(6),
            cancel_btn
        ]
        .align_y(iced::Alignment::Center)
        .padding([6, 12]),
    )
    .width(Length::Fill)
    .style(|theme| {
        let palette = theme.palette();
        iced::widget::container::Style {
            background: Some(iced::Background::Color(iced::Color {
                r: 0.5,
                g: 0.1,
                b: 0.1,
                a: 0.5,
            })),
            border: iced::Border {
                color: palette.danger,
                width: 0.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        }
    })
    .into()
}

/// Maximum height (in logical px) of the error banner's scrollable text area
/// so a long or multi-line error never covers the rest of the window.
const ERROR_BANNER_MAX_HEIGHT: f32 = 120.0;

/// Maximum characters rendered inside the error banner; the Copy button always
/// copies the full untruncated message.
const ERROR_BANNER_MAX_CHARS: usize = 2000;

/// Render an error banner at the top of the window with a dismiss button.
fn error_banner<'a>(message: &str, c: &ThemeColors) -> Element<'a, Message> {
    let icon = icon!(icons::EXCLAMATION_TRIANGLE, 14, c.red);

    let displayed = gitkraft_core::truncate_str(message, ERROR_BANNER_MAX_CHARS);
    let msg = text(displayed)
        .size(13)
        .color(c.text_primary)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph);

    let msg_area = container(
        iced::widget::scrollable(msg)
            .width(Length::Fill)
            .direction(view_utils::thin_scrollbar())
            .style(theme::overlay_scrollbar),
    )
    .width(Length::Fill)
    .max_height(ERROR_BANNER_MAX_HEIGHT);

    let copy = iced::widget::tooltip(
        iced::widget::button(icon!(icons::CLIPBOARD, 14, c.text_secondary))
            .padding([2, 6])
            .on_press(Message::CopyText(message.to_string())),
        container(text("Copy error").size(11))
            .padding([4, 8])
            .style(theme::context_menu_style),
        iced::widget::tooltip::Position::Bottom,
    );

    let dismiss = iced::widget::button(icon!(icons::X_CIRCLE, 14, c.text_secondary))
        .padding([2, 6])
        .on_press(Message::DismissError);

    let banner_row = row![
        icon,
        Space::new().width(8),
        msg_area,
        Space::new().width(8),
        copy,
        Space::new().width(4),
        dismiss,
    ]
    .align_y(Alignment::Start)
    .padding([6, 12])
    .width(Length::Fill);

    container(banner_row)
        .width(Length::Fill)
        .style(theme::error_banner_style)
        .into()
}

/// Render the search overlay — a centered panel with an input and results list.
/// When a commit is selected, the panel expands to show changed files and diffs.
fn search_overlay<'a>(state: &'a GitKraft, c: &ThemeColors) -> Element<'a, Message> {
    use iced::widget::{
        Space, button, checkbox, column, container, mouse_area, row, scrollable, text, text_input,
    };
    use iced::{Alignment, Length};

    // Clamp dialog size to the window (16px margin each side).
    let (win_w, win_h) = (state.window_width, state.window_height);
    let sw = move |w: f32| crate::layout::clamp_dialog(w, win_w);
    let sh = move |h: f32| crate::layout::clamp_dialog(h, win_h);

    let has_diff_files = !state.search_diff_files.is_empty();
    let has_diff_content = !state.search_diff_content.is_empty();

    // ── Close button ──────────────────────────────────────────────────────
    let close_btn = button(text("\u{2715}").size(14).color(c.text_secondary))
        .padding([4, 8])
        .style(theme::ghost_button)
        .on_press(Message::ToggleSearch);

    // ── Left panel: search input + commit results ─────────────────────────
    let input = text_input("Search commits…", &state.search_query)
        .on_input(Message::SearchQueryChanged)
        .on_submit(Message::ConfirmSearchResult)
        .padding(10)
        .size(16);

    let mut results_col = column![].spacing(2).width(Length::Fill);

    if state.search_results.is_empty() && state.search_query.len() >= 2 {
        results_col = results_col.push(
            container(text("No results found").size(13).color(c.muted))
                .padding([12, 8])
                .width(Length::Fill)
                .center_x(Length::Fill),
        );
    }

    for (i, commit) in state.search_results.iter().take(50).enumerate() {
        let is_selected = state.search_selected == Some(i);
        let is_diffed = state
            .search_diff_oid
            .as_ref()
            .is_some_and(|oid| *oid == commit.oid);
        let bg_style = row_style!(
            is_diffed => theme::selected_row_style,
            is_selected => theme::selected_row_style,
        );

        let oid_label = text(commit.short_oid())
            .size(12)
            .color(c.accent)
            .font(iced::Font::MONOSPACE);

        let summary_label = text(&commit.summary).size(13).color(c.text_primary);

        let author_label = text(&commit.author_name).size(11).color(c.text_secondary);

        let time_label = text(commit.relative_time()).size(11).color(c.muted);

        let row_content = row![
            oid_label,
            Space::new().width(8),
            summary_label,
            Space::new().width(Length::Fill),
            author_label,
            Space::new().width(8),
            time_label,
        ]
        .align_y(Alignment::Center)
        .padding([6, 10]);

        let result_btn = button(row_content)
            .padding(0)
            .width(Length::Fill)
            .style(theme::ghost_button)
            .on_press(Message::ConfirmSearchResult);

        let result_row: Element<'a, Message> =
            mouse_area(container(result_btn).width(Length::Fill).style(bg_style))
                .on_press(Message::SelectSearchResult(i))
                .on_right_press(Message::OpenSearchResultContextMenu(i))
                .into();

        results_col = results_col.push(result_row);
    }

    let result_count = if !state.search_results.is_empty() {
        text(format!("{} result(s)", state.search_results.len()))
            .size(11)
            .color(c.muted)
    } else {
        text("").size(1)
    };

    let left_header = row![
        icon!(icons::CLOCK_HISTORY, 16, c.accent),
        Space::new().width(8),
        text("Search Commits").size(16).color(c.text_primary),
        Space::new().width(Length::Fill),
        result_count,
        Space::new().width(8),
        close_btn,
    ]
    .align_y(Alignment::Center)
    .padding([8, 12]);

    let scrollable_results = scrollable(results_col)
        .height(Length::Fill)
        .direction(crate::view_utils::thin_scrollbar())
        .style(crate::theme::overlay_scrollbar);

    let left_panel = column![left_header, input, scrollable_results]
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(4);

    // ── Right panel: file list + diff (only when a commit is selected) ────
    let panel: Element<'a, Message> = if has_diff_content {
        // Show combined diff content for the selected file(s)
        let file_count = state.search_diff_content.len();
        let title_label = if file_count == 1 {
            state.search_diff_content[0].display_path().to_string()
        } else {
            format!("{file_count} file(s)")
        };

        let back_btn = button(
            row![
                text("← ").size(14).color(c.accent),
                text("Back to file list").size(13).color(c.text_primary),
            ]
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(theme::ghost_button)
        .on_press(Message::SearchDiffBack);

        let close_btn2 = button(text("\u{2715}").size(14).color(c.text_secondary))
            .padding([4, 8])
            .style(theme::ghost_button)
            .on_press(Message::ToggleSearch);

        let diff_header = row![
            back_btn,
            Space::new().width(Length::Fill),
            text(title_label).size(13).color(c.accent),
            Space::new().width(8),
            close_btn2,
        ]
        .align_y(Alignment::Center)
        .padding([4, 8]);

        let mut diff_lines_col = column![].spacing(0).width(Length::Fill);
        for diff in &state.search_diff_content {
            // File separator header
            let status_color = match diff.status.color_category() {
                gitkraft_core::StatusColorCategory::Added => c.green,
                gitkraft_core::StatusColorCategory::Modified => c.yellow,
                gitkraft_core::StatusColorCategory::Deleted => c.red,
                gitkraft_core::StatusColorCategory::Renamed => c.accent,
            };
            if file_count > 1 {
                diff_lines_col = diff_lines_col.push(
                    container(
                        row![
                            text(format!("{}", diff.status))
                                .size(12)
                                .color(status_color)
                                .font(iced::Font::MONOSPACE),
                            Space::new().width(8),
                            text(diff.display_path()).size(13).color(c.text_primary),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .padding([6, 8])
                    .width(Length::Fill)
                    .style(theme::surface_style),
                );
            }
            for hunk in &diff.hunks {
                for line in &hunk.lines {
                    let (prefix, content, color) = match line {
                        gitkraft_core::DiffLine::Context(s) => (" ", s.as_str(), c.diff_context),
                        gitkraft_core::DiffLine::Addition(s) => ("+", s.as_str(), c.green),
                        gitkraft_core::DiffLine::Deletion(s) => ("-", s.as_str(), c.red),
                        gitkraft_core::DiffLine::HunkHeader(s) => ("@@", s.as_str(), c.accent),
                    };
                    diff_lines_col = diff_lines_col.push(
                        text(format!("{prefix} {content}"))
                            .size(12)
                            .color(color)
                            .font(iced::Font::MONOSPACE),
                    );
                }
            }
        }

        let scrollable_diff = scrollable(
            container(diff_lines_col)
                .padding([4, 8])
                .width(Length::Fill),
        )
        .height(Length::Fill)
        .direction(crate::view_utils::thin_scrollbar())
        .style(crate::theme::overlay_scrollbar);

        let right_panel = column![diff_header, scrollable_diff]
            .width(Length::Fill)
            .height(Length::Fill)
            .spacing(4);

        let content = row![
            container(left_panel).width(Length::FillPortion(2)),
            container(right_panel).width(Length::FillPortion(3)),
        ]
        .spacing(4)
        .width(Length::Fill)
        .height(Length::Fill);

        container(theme::shaped(content, c))
            .width(sw(1100.0))
            .height(sh(600.0))
            .style(theme::context_menu_style)
            .padding(8)
            .into()
    } else if has_diff_files {
        // Show file list for the selected commit
        let oid_short = state
            .search_diff_oid
            .as_ref()
            .map(|o| &o[..7.min(o.len())])
            .unwrap_or("???");

        let file_count = state.search_diff_files.len();
        let selected_count = state.search_diff_selected.len();

        let select_all_label = if selected_count == file_count {
            "Deselect All"
        } else {
            "Select All"
        };

        let select_all_btn = button(text(select_all_label).size(12).color(c.accent))
            .padding([4, 8])
            .style(theme::ghost_button)
            .on_press(Message::ToggleSearchDiffSelectAll);

        let diff_selected_btn: Element<'a, Message> = if selected_count > 0 {
            button(
                text(format!("Diff Selected ({selected_count})"))
                    .size(12)
                    .color(c.green),
            )
            .padding([4, 8])
            .style(theme::ghost_button)
            .on_press(Message::DiffSelectedFiles)
            .into()
        } else {
            Space::new().width(0).into()
        };

        let close_btn3 = button(text("\u{2715}").size(14).color(c.text_secondary))
            .padding([4, 8])
            .style(theme::ghost_button)
            .on_press(Message::ToggleSearch);

        let right_header = row![
            text(format!("Files changed vs working tree ({oid_short})"))
                .size(14)
                .color(c.text_primary),
            Space::new().width(Length::Fill),
            text(format!("{file_count} file(s)"))
                .size(11)
                .color(c.muted),
            Space::new().width(8),
            diff_selected_btn,
            Space::new().width(4),
            select_all_btn,
            Space::new().width(4),
            close_btn3,
        ]
        .align_y(Alignment::Center)
        .padding([8, 12]);

        let mut files_col = column![].spacing(2).width(Length::Fill);

        for (i, file) in state.search_diff_files.iter().enumerate() {
            let is_checked = state.search_diff_selected.contains(&i);
            let status_str = format!("{}", file.status);
            let status_color = match file.status.color_category() {
                gitkraft_core::StatusColorCategory::Added => c.green,
                gitkraft_core::StatusColorCategory::Modified => c.yellow,
                gitkraft_core::StatusColorCategory::Deleted => c.red,
                gitkraft_core::StatusColorCategory::Renamed => c.accent,
            };

            let file_row = button(
                row![
                    checkbox(is_checked).on_toggle(move |_| Message::ToggleSearchDiffFile(i)),
                    Space::new().width(4),
                    text(status_str)
                        .size(12)
                        .color(status_color)
                        .font(iced::Font::MONOSPACE),
                    Space::new().width(8),
                    text(file.display_path()).size(13).color(c.text_primary),
                    Space::new().width(Length::Fill),
                ]
                .align_y(Alignment::Center)
                .padding([4, 8]),
            )
            .padding(0)
            .width(Length::Fill)
            .style(theme::ghost_button)
            .on_press(Message::ViewSearchDiffFile(i));

            files_col = files_col.push(file_row);
        }

        let scrollable_files = scrollable(files_col)
            .height(Length::Fill)
            .direction(crate::view_utils::thin_scrollbar())
            .style(crate::theme::overlay_scrollbar);

        let right_panel = column![right_header, scrollable_files]
            .width(Length::Fill)
            .height(Length::Fill)
            .spacing(4);

        let content = row![
            container(left_panel).width(Length::FillPortion(2)),
            container(right_panel).width(Length::FillPortion(3)),
        ]
        .spacing(4)
        .width(Length::Fill)
        .height(Length::Fill);

        container(theme::shaped(content, c))
            .width(1100)
            .height(600)
            .style(theme::context_menu_style)
            .padding(8)
            .into()
    } else {
        // No commit selected yet — just show the search panel
        container(theme::shaped(left_panel, c))
            .width(sw(700.0))
            .height(sh(500.0))
            .style(theme::context_menu_style)
            .padding(8)
            .into()
    };

    // Center the panel on screen with a backdrop
    let backdrop = mouse_area(
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .style(theme::backdrop_style),
    )
    .on_press(Message::ToggleSearch);

    // Wrap the panel in a mouse_area that swallows clicks so they don't
    // bubble up to the backdrop and dismiss the dialog.
    let panel_intercepted = mouse_area(panel).on_press(Message::Noop);

    let centered = container(panel_intercepted)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill);

    iced::widget::stack![backdrop, centered].into()
}

/// Build context menu items for an unstaged or staged file.
///
/// `staged` controls whether this is for a staged file (`true`) or unstaged
/// file (`false`), which determines the labels, messages, and available actions.
fn file_context_menu_items<'a>(
    state: &'a GitKraft,
    c: &ThemeColors,
    path: &str,
    staged: bool,
    menu_item: impl Fn(&str, Message) -> iced::widget::Button<'a, Message>,
) -> iced::widget::Column<'a, Message> {
    use iced::widget::column;

    // The files the menu acts on: all selected rows, or just this one.
    let selected_paths = file_menu_paths(state, path, staged);
    let selected_count = selected_paths.len();
    let is_multi = selected_count > 1;

    let header_text = if is_multi {
        format!("{} files selected", selected_count)
    } else {
        let prefix = if staged { "Staged" } else { "Unstaged" };
        format!("{}: {}", prefix, gitkraft_core::path_basename(path))
    };
    let header = view_utils::context_menu_header::<Message>(header_text, c.muted);

    let mut col = column![header];

    if is_multi {
        // Batch operations for multi-select. Stage / Unstage Selected act on
        // the classic lists' selections; the GitHub Desktop layout stages
        // its selection with Space and the checkboxes.
        if state.layout_style == LayoutStyle::Classic {
            let (action_label, action_msg) = if staged {
                ("Unstage", Message::UnstageSelected)
            } else {
                ("Stage", Message::StageSelected)
            };
            col = col.push(menu_item(
                &format!("{} {} file(s)", action_label, selected_count),
                action_msg,
            ));
            col = col.push(view_utils::context_menu_separator::<Message>());
        }
        col = col.push(menu_item(
            &format!("Open {} file(s) in editor", selected_count),
            Message::OpenFilesInEditor(selected_paths.clone()),
        ));
        col = col.push(menu_item(
            &format!("Open {} file(s)", selected_count),
            Message::OpenFilesInDefaultProgram(selected_paths.clone()),
        ));
        col = col.push(view_utils::context_menu_separator::<Message>());
        col = col.push(menu_item(
            &format!("Discard changes in {} files\u{2026}", selected_count),
            Message::AskDiscard(selected_paths.clone()),
        ));
    } else {
        // Single file operations
        col = col.push(menu_item(
            "File History",
            Message::ViewFileHistory(path.to_string()),
        ));
        col = col.push(menu_item(
            "File Blame",
            Message::ViewFileBlame(path.to_string()),
        ));
        col = col.push(view_utils::context_menu_separator::<Message>());
        col = col.push(menu_item(
            "View diff",
            Message::LoadStagingFileDiff(path.to_string(), staged),
        ));
        col = col.push(menu_item(
            "Preview file",
            Message::PreviewFile(path.to_string()),
        ));
        col = col.push(menu_item(
            "Open in editor",
            Message::OpenInEditor(path.to_string()),
        ));
        col = col.push(menu_item(
            "Open file",
            Message::OpenInDefaultProgram(path.to_string()),
        ));
        col = col.push(view_utils::context_menu_separator::<Message>());

        if staged {
            col = col.push(menu_item(
                "Unstage file",
                Message::UnstageFile(path.to_string()),
            ));
        } else {
            col = col.push(menu_item(
                "Stage file",
                Message::StageFile(path.to_string()),
            ));
        }
        col = col.push(view_utils::context_menu_separator::<Message>());
        col = col.push(menu_item(
            "Discard changes\u{2026}",
            Message::AskDiscard(vec![path.to_string()]),
        ));
    }

    // Add to .gitignore, as in GitHub Desktop.
    let ignore_entries = gitignore_menu_entries(&selected_paths);
    if !ignore_entries.is_empty() {
        col = col.push(view_utils::context_menu_separator::<Message>());
        for (label, msg) in ignore_entries {
            col = col.push(menu_item(&label, msg));
        }
    }

    // Footer: copy info & show in folder
    col = col.push(view_utils::context_menu_separator::<Message>());
    col = col.push(menu_item(
        "Copy filename",
        Message::CopyText(gitkraft_core::path_basename(path).to_string()),
    ));
    col = col.push(menu_item(
        "Copy file path",
        Message::CopyText(path.to_string()),
    ));
    col = col.push(menu_item(
        "Show in folder",
        Message::ShowInFolder(path.to_string()),
    ));

    // Delete file is only available for unstaged files
    if !staged {
        col = col.push(view_utils::context_menu_separator::<Message>());
        col = col.push(menu_item(
            "Delete file",
            Message::DeleteFile(path.to_string()),
        ));
    }

    col
}

/// Files a changed file's context menu acts on: every selected row when the
/// right-clicked file is one of several selected, otherwise just that file.
fn file_menu_paths(state: &GitKraft, path: &str, staged: bool) -> Vec<String> {
    let tab = state.active_tab();
    if state.layout_style == LayoutStyle::GitHubDesktop {
        let selection = &tab.changes_selection;
        if selection.paths.len() > 1 && selection.contains(path) {
            return features::github_layout::changes::changed_paths(tab)
                .into_iter()
                .filter(|p| selection.contains(p))
                .collect();
        }
    } else {
        let (changes, selected) = if staged {
            (&tab.staged_changes, &tab.selected_staged)
        } else {
            (&tab.unstaged_changes, &tab.selected_unstaged)
        };
        if selected.len() > 1 {
            return changes
                .iter()
                .map(|d| d.display_path())
                .filter(|p| selected.contains(*p))
                .map(str::to_string)
                .collect();
        }
    }
    vec![path.to_string()]
}

/// Most "Add all *.ext files" items a menu shows (as GitHub Desktop).
const MAX_IGNORE_EXTENSIONS: usize = 5;

/// "Add to .gitignore" items, as (label, message), for the files `paths`: the
/// file itself (or all of them), one of its folders, and every file with the
/// same extension. `.gitignore` files are never offered.
fn gitignore_menu_entries(paths: &[String]) -> Vec<(String, Message)> {
    use gitkraft_core::IgnoreTarget;
    use gitkraft_core::features::ignore::{file_extension, is_gitignore, parent_folders};

    let files: Vec<String> = paths.iter().filter(|p| !is_gitignore(p)).cloned().collect();
    let mut entries = Vec::new();
    match files.as_slice() {
        [] => return entries,
        [file] => {
            entries.push((
                "Add file to .gitignore".to_string(),
                Message::AddToGitignore(IgnoreTarget::Files(vec![file.clone()])),
            ));
            if !parent_folders(file).is_empty() {
                entries.push((
                    "Add folder to .gitignore\u{2026}".to_string(),
                    Message::OpenIgnoreFolderMenu(file.clone()),
                ));
            }
        }
        _ => entries.push((
            format!("Add {} selected files to .gitignore", files.len()),
            Message::AddToGitignore(IgnoreTarget::Files(files.clone())),
        )),
    }

    let mut extensions: Vec<&str> = Vec::new();
    for ext in files.iter().filter_map(|f| file_extension(f)) {
        if !extensions.contains(&ext) && extensions.len() < MAX_IGNORE_EXTENSIONS {
            extensions.push(ext);
        }
    }
    entries.extend(extensions.into_iter().map(|ext| {
        (
            format!("Add all *.{ext} files to .gitignore"),
            Message::AddToGitignore(IgnoreTarget::Extension(ext.to_string())),
        )
    }));
    entries
}

/// Build the context menu panel widget for the currently active menu.
fn context_menu_panel<'a>(state: &'a GitKraft, c: &ThemeColors) -> Element<'a, Message> {
    use iced::widget::{Space, button, column, row, text};
    use iced::{Alignment, Length};

    let text_primary = c.text_primary;
    let menu_item = move |label: &str, msg: Message| {
        button(
            row![
                Space::new().width(4),
                text(label.to_string()).size(13).color(text_primary),
            ]
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .width(Length::Fill)
        .style(theme::context_menu_item)
        .on_press(msg)
    };

    match &state.active_tab().context_menu {
        Some(crate::state::ContextMenu::Branch {
            name, is_current, ..
        }) => {
            let tab = state.active_tab();
            let remote = tab
                .remotes
                .first()
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "origin".to_string());

            // Look up the branch tip OID for SHA copy and tag creation.
            let tip_oid: Option<String> = tab
                .branches
                .iter()
                .find(|b| &b.name == name)
                .and_then(|b| b.target_oid.clone());

            let header =
                view_utils::context_menu_header::<Message>(format!("Branch: {name}"), c.muted);

            let mut col = column![header];

            // Group 1: Checkout (when not on this branch)
            if !is_current {
                col = col.push(menu_item("Checkout", Message::CheckoutBranch(name.clone())));
            }

            // Group 2: Remote sync
            let push_label = format!("Push to {remote}");
            let pull_label = format!("Pull from {remote} (rebase)");
            col = col
                .push(menu_item(&push_label, Message::PushBranch(name.clone())))
                .push(menu_item(&pull_label, Message::PullBranch(name.clone())));

            // Group 3: Rebase / merge
            col = col.push(view_utils::context_menu_separator::<Message>());
            let rebase_label = format!("Rebase current onto '{name}'");
            col = col.push(menu_item(&rebase_label, Message::RebaseOnto(name.clone())));
            if !is_current {
                col = col.push(menu_item(
                    "Merge into current branch",
                    Message::MergeBranch(name.clone()),
                ));
            }

            // Group 4: Branch management
            col = col.push(view_utils::context_menu_separator::<Message>());
            col = col
                .push(menu_item(
                    "Rename\u{2026}",
                    Message::BeginRenameBranch(name.clone()),
                ))
                .push(menu_item("Delete", Message::DeleteBranch(name.clone())));

            // Group 5: Copy info
            col = col.push(view_utils::context_menu_separator::<Message>());
            col = col.push(menu_item(
                "Copy branch name",
                Message::CopyText(name.clone()),
            ));
            if let Some(ref oid) = tip_oid {
                col = col.push(menu_item(
                    "Copy tip commit SHA",
                    Message::CopyText(oid.clone()),
                ));
            }

            // Group 6: Tag creation
            if let Some(oid) = tip_oid {
                col = col.push(view_utils::context_menu_separator::<Message>());
                col = col
                    .push(menu_item(
                        "Create tag here",
                        Message::BeginCreateTag(oid.clone(), false),
                    ))
                    .push(menu_item(
                        "Create annotated tag here\u{2026}",
                        Message::BeginCreateTag(oid, true),
                    ));
            }

            col.into()
        }

        Some(crate::state::ContextMenu::RemoteBranch { name }) => {
            // Extract remote and branch parts for display
            let (remote, short_name) = name.split_once('/').unwrap_or(("", name.as_str()));

            let header =
                view_utils::context_menu_header::<Message>(format!("Remote: {name}"), c.muted);

            // Check if a local branch with the same short name already exists
            let local_exists =
                state.active_tab().branches.iter().any(|b| {
                    b.branch_type == gitkraft_core::BranchType::Local && b.name == short_name
                });

            let mut col = column![header];

            // Checkout (only if no local branch with same name exists)
            if !local_exists {
                col = col.push(menu_item(
                    &format!("Checkout as '{short_name}'"),
                    Message::CheckoutRemoteBranch(name.clone()),
                ));
            }

            // Merge into the checked-out branch (like pulling it)
            col = col.push(menu_item(
                "Merge into current branch",
                Message::MergeRemoteBranch(name.clone()),
            ));

            // Delete from remote
            col = col.push(view_utils::context_menu_separator::<Message>());
            col = col.push(menu_item(
                &format!("Delete from {remote}"),
                Message::DeleteRemoteBranch(name.clone()),
            ));

            // Copy info
            col = col.push(view_utils::context_menu_separator::<Message>());
            col = col.push(menu_item(
                "Copy branch name",
                Message::CopyText(name.clone()),
            ));
            col = col.push(menu_item(
                &format!("Copy short name '{short_name}'"),
                Message::CopyText(short_name.to_string()),
            ));

            // Look up tip OID
            let tip_oid: Option<String> = state
                .active_tab()
                .branches
                .iter()
                .find(|b| &b.name == name)
                .and_then(|b| b.target_oid.clone());

            if let Some(ref oid) = tip_oid {
                col = col.push(menu_item(
                    "Copy tip commit SHA",
                    Message::CopyText(oid.clone()),
                ));
            }

            col.into()
        }

        Some(crate::state::ContextMenu::Commit { index, oid }) => {
            let tab = state.active_tab();
            let multi_count = tab.selected_commits.len();

            if multi_count > 1 {
                // ── Multi-commit ─────────────────────────────────────────────────
                let header = view_utils::context_menu_header::<Message>(
                    format!("{} commits selected", multi_count),
                    c.accent,
                );

                // Collect OIDs for the selected commits in selection order
                let oids: Vec<String> = tab
                    .selected_commits
                    .iter()
                    .filter_map(|&i| tab.commits.get(i).map(|c| c.oid.clone()))
                    .collect();

                let shas_joined = oids
                    .iter()
                    .filter_map(|o| tab.commits.iter().find(|c| c.oid == *o))
                    .map(|c| c.short_oid().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");

                let messages_joined = oids
                    .iter()
                    .filter_map(|o| tab.commits.iter().find(|c| c.oid == *o))
                    .map(|c| c.summary.trim().to_string())
                    .collect::<Vec<_>>()
                    .join("\n\n");

                let mut col = column![header];
                col = col.push(menu_item(
                    &format!("Cherry-pick {} commits", multi_count),
                    Message::CherryPickCommits(oids.clone()),
                ));
                col = col.push(menu_item(
                    &format!("Revert {} commits", multi_count),
                    Message::RevertCommits(oids),
                ));
                col = col.push(view_utils::context_menu_separator::<Message>());
                col = col.push(menu_item(
                    "Copy commit SHAs",
                    Message::CopyText(shas_joined),
                ));
                col = col.push(menu_item(
                    "Copy commit messages",
                    Message::CopyText(messages_joined),
                ));
                col.into()
            } else {
                // ── Single commit ────────────────────────────────────────────
                let short = gitkraft_core::utils::short_oid_str(oid);
                let msg_text = tab
                    .commits
                    .get(*index)
                    .map(|c| c.summary.clone())
                    .unwrap_or_default();

                let header =
                    view_utils::context_menu_header::<Message>(format!("Commit: {short}"), c.muted);

                let mut col = column![header];

                for (group_idx, group) in gitkraft_core::COMMIT_MENU_GROUPS.iter().enumerate() {
                    if group_idx > 0 {
                        col = col.push(view_utils::context_menu_separator::<Message>());
                    }
                    for &kind in *group {
                        let msg = match kind.as_simple_action() {
                            // No input needed — dispatch directly
                            Some(action) => Message::ExecuteCommitAction(oid.clone(), action),
                            // Needs input — use the existing Begin* messages
                            None => match kind {
                                gitkraft_core::CommitActionKind::CreateBranchHere => {
                                    Message::BeginCreateBranchAtCommit(oid.clone())
                                }
                                gitkraft_core::CommitActionKind::CreateTag => {
                                    Message::BeginCreateTag(oid.clone(), false)
                                }
                                gitkraft_core::CommitActionKind::CreateAnnotatedTag => {
                                    Message::BeginCreateTag(oid.clone(), true)
                                }
                                _ => Message::Noop,
                            },
                        };
                        col = col.push(menu_item(kind.label(), msg));
                    }
                }

                // Copy group — metadata, not a git operation
                col = col.push(view_utils::context_menu_separator::<Message>());
                col = col
                    .push(menu_item("Copy commit SHA", Message::CopyText(oid.clone())))
                    .push(menu_item(
                        "Copy commit message",
                        Message::CopyText(msg_text),
                    ));

                col.into()
            }
        }

        Some(crate::state::ContextMenu::Stash { index }) => {
            let index = *index;
            let header =
                view_utils::context_menu_header::<Message>(format!("stash@{{{index}}}"), c.muted);

            column![
                header,
                menu_item("View diff", Message::ViewStashDiff(index)),
                menu_item("Apply (keep stash)", Message::StashApply(index)),
                menu_item("Pop (apply + remove)", Message::StashPop(index)),
                view_utils::context_menu_separator::<Message>(),
                menu_item("Drop (delete)", Message::StashDrop(index)),
            ]
            .into()
        }

        Some(crate::state::ContextMenu::UnstagedFile { path }) => {
            file_context_menu_items(state, c, path, false, menu_item).into()
        }

        Some(crate::state::ContextMenu::StagedFile { path }) => {
            file_context_menu_items(state, c, path, true, menu_item).into()
        }

        Some(crate::state::ContextMenu::IgnoreFolder { path }) => {
            let header = view_utils::context_menu_header::<Message>(
                "Add folder to .gitignore".to_string(),
                c.muted,
            );
            let mut col = column![header];
            for dir in gitkraft_core::features::ignore::parent_folders(path) {
                col = col.push(menu_item(
                    &format!("/{dir}/"),
                    Message::AddToGitignore(gitkraft_core::IgnoreTarget::Folder(dir.to_string())),
                ));
            }
            col.into()
        }

        Some(crate::state::ContextMenu::CommitFile { oid, file_path }) => {
            let tab = state.active_tab();
            let multi_count = tab.selected_commit_file_indices.len();

            if multi_count > 1 {
                // ── Multi-file ────────────────────────────────────────────────────
                let header = view_utils::context_menu_header::<Message>(
                    format!("{} files selected", multi_count),
                    c.accent,
                );

                // Collect file paths in selection order
                let file_paths: Vec<String> = tab
                    .selected_commit_file_indices
                    .iter()
                    .filter_map(|&i| {
                        tab.commit_files
                            .get(i)
                            .map(|f| f.display_path().to_string())
                    })
                    .collect();

                let paths_joined = file_paths.join("\n");

                let mut col = column![header];

                // Group 1: actions
                col = col.push(menu_item(
                    &format!("Diff {} files with working tree", multi_count),
                    Message::DiffMultiWithWorkingTree(oid.clone(), file_paths.clone()),
                ));
                col = col.push(menu_item(
                    &format!("Checkout {} files from this commit", multi_count),
                    Message::CheckoutMultiFilesAtCommit(oid.clone(), file_paths),
                ));

                // Group 2: copy
                col = col.push(view_utils::context_menu_separator::<Message>());
                col = col.push(menu_item(
                    "Copy file paths",
                    Message::CopyText(paths_joined),
                ));
                col = col.push(menu_item("Copy commit SHA", Message::CopyText(oid.clone())));

                col.into()
            } else {
                // ── Single file ───────────────────────────────────────────────────
                let file_name = gitkraft_core::path_basename(file_path);
                let header = view_utils::context_menu_header::<Message>(
                    format!("File: {}", file_name),
                    c.muted,
                );

                // Group 0: file analysis
                let mut col = column![header];
                col = col.push(menu_item(
                    "File History",
                    Message::ViewFileHistory(file_path.clone()),
                ));
                col = col.push(menu_item(
                    "File Blame",
                    Message::ViewFileBlame(file_path.clone()),
                ));
                col = col.push(view_utils::context_menu_separator::<Message>());

                // Group 1: file actions
                col = col.push(menu_item(
                    "Diff with working tree",
                    Message::DiffFileWithWorkingTree(oid.clone(), file_path.clone()),
                ));
                col = col.push(menu_item(
                    "Checkout file from this commit",
                    Message::CheckoutFileAtCommit(oid.clone(), file_path.clone()),
                ));
                col = col.push(menu_item(
                    "Preview file",
                    Message::PreviewFile(file_path.clone()),
                ));

                // Group 2: copy info
                col = col.push(view_utils::context_menu_separator::<Message>());
                col = col.push(menu_item(
                    "Copy filename",
                    Message::CopyText(file_name.to_string()),
                ));
                col = col.push(menu_item(
                    "Copy file path",
                    Message::CopyText(file_path.clone()),
                ));
                col = col.push(menu_item("Copy commit SHA", Message::CopyText(oid.clone())));

                // Group 3: open
                col = col.push(view_utils::context_menu_separator::<Message>());
                col = col.push(menu_item(
                    "Open in editor",
                    Message::OpenInEditor(file_path.clone()),
                ));
                col = col.push(menu_item(
                    "Open in default program",
                    Message::OpenInDefaultProgram(file_path.clone()),
                ));
                col = col.push(menu_item(
                    "Show in folder",
                    Message::ShowInFolder(file_path.clone()),
                ));

                col.into()
            }
        }

        None => Space::new().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitkraft_core::{DiffFileEntry, FileStatus, IgnoreTarget};

    fn entry(path: &str) -> DiffFileEntry {
        DiffFileEntry {
            old_file: path.into(),
            new_file: path.into(),
            status: FileStatus::Modified,
        }
    }

    fn paths(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    fn labels(names: &[&str]) -> Vec<String> {
        gitignore_menu_entries(&paths(names))
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    }

    fn targets(names: &[&str]) -> Vec<IgnoreTarget> {
        gitignore_menu_entries(&paths(names))
            .into_iter()
            .filter_map(|(_, msg)| match msg {
                Message::AddToGitignore(target) => Some(target),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn one_file_offers_itself_its_folders_and_its_extension() {
        assert_eq!(
            labels(&["src/ui/a.rs"]),
            [
                "Add file to .gitignore",
                "Add folder to .gitignore\u{2026}",
                "Add all *.rs files to .gitignore",
            ]
        );
        assert!(matches!(
            &gitignore_menu_entries(&paths(&["src/ui/a.rs"]))[1].1,
            Message::OpenIgnoreFolderMenu(p) if p == "src/ui/a.rs"
        ));
        assert_eq!(
            targets(&["src/ui/a.rs"]),
            [
                IgnoreTarget::Files(paths(&["src/ui/a.rs"])),
                IgnoreTarget::Extension("rs".into()),
            ]
        );
    }

    #[test]
    fn a_root_dotfile_offers_only_itself() {
        assert_eq!(labels(&[".env"]), ["Add file to .gitignore"]);
    }

    #[test]
    fn gitignore_files_are_never_offered() {
        assert!(labels(&[".gitignore"]).is_empty());
        assert!(labels(&["sub/.gitignore"]).is_empty());
        // Left out of a selection, leaving one file.
        assert_eq!(
            targets(&["a.txt", ".gitignore"]),
            [
                IgnoreTarget::Files(paths(&["a.txt"])),
                IgnoreTarget::Extension("txt".into()),
            ]
        );
    }

    #[test]
    fn several_files_go_in_one_item_with_at_most_five_extensions() {
        let names = [
            "a.rs", "b.rs", "c.md", "d.toml", "e.json", "f.lock", "g.txt", "h",
        ];
        let got = labels(&names);
        assert_eq!(got[0], "Add 8 selected files to .gitignore");
        assert_eq!(
            got[1..],
            [
                "Add all *.rs files to .gitignore",
                "Add all *.md files to .gitignore",
                "Add all *.toml files to .gitignore",
                "Add all *.json files to .gitignore",
                "Add all *.lock files to .gitignore",
            ]
        );
        assert_eq!(targets(&names)[0], IgnoreTarget::Files(paths(&names)));
    }

    #[test]
    fn two_pane_menu_covers_the_selection_only_when_the_clicked_row_is_in_it() {
        let mut state = GitKraft::new();
        state.layout_style = LayoutStyle::GitHubDesktop;
        let tab = state.active_tab_mut();
        tab.unstaged_changes = vec![entry("c.rs"), entry("b.rs"), entry("a.rs")];
        tab.changes_selection.paths = ["c.rs", "a.rs"].map(String::from).into();

        // Rows are listed in Changes-list order.
        assert_eq!(file_menu_paths(&state, "c.rs", false), ["a.rs", "c.rs"]);
        assert_eq!(file_menu_paths(&state, "b.rs", false), ["b.rs"]);

        state.active_tab_mut().changes_selection.paths = ["a.rs"].map(String::from).into();
        assert_eq!(file_menu_paths(&state, "a.rs", false), ["a.rs"]);
    }

    #[test]
    fn untrack_question_names_one_file_or_counts_several() {
        let one = untrack_question(&paths(&["odrfid/serial.csv"]));
        assert!(one.starts_with("'serial.csv' is tracked by git, so .gitignore does not hide it."));
        let two = untrack_question(&paths(&["a.csv", "b.csv"]));
        assert!(two.starts_with("2 files are tracked by git, so .gitignore does not hide them."));
    }

    #[test]
    fn discard_question_names_one_file_counts_several_and_the_new_ones() {
        use gitkraft_core::{DiffFileEntry, FileStatus};
        let with = |path: &str, status| DiffFileEntry {
            old_file: path.into(),
            new_file: path.into(),
            status,
        };
        let mut state = GitKraft::new();
        let tab = state.active_tab_mut();
        tab.unstaged_changes = vec![
            with("src/a.rs", FileStatus::Modified),
            with("new.rs", FileStatus::Untracked),
        ];
        tab.staged_changes = vec![with("added.rs", FileStatus::New)];
        let question = |state: &mut GitKraft, files: &[&str]| {
            state.active_tab_mut().pending_discard = paths(files);
            discard_question(state.active_tab())
        };

        assert_eq!(
            question(&mut state, &["src/a.rs"]),
            "Discard changes in 'a.rs'? This cannot be undone."
        );
        assert_eq!(
            question(&mut state, &["new.rs"]),
            "Delete the new file 'new.rs'? This cannot be undone."
        );
        assert_eq!(
            question(&mut state, &["src/a.rs", "added.rs"]),
            "Discard changes in 2 files? 1 new file(s) among them will be deleted. \
             This cannot be undone."
        );
        assert_eq!(
            question(&mut state, &["src/a.rs", "src/a.rs"]),
            "Discard changes in 2 files? This cannot be undone."
        );
    }

    #[test]
    fn classic_menu_covers_the_selected_files_of_its_list() {
        let mut state = GitKraft::new();
        state.layout_style = LayoutStyle::Classic;
        let tab = state.active_tab_mut();
        tab.unstaged_changes = vec![entry("a.rs"), entry("b.rs")];
        tab.staged_changes = vec![entry("s.rs")];
        assert_eq!(file_menu_paths(&state, "a.rs", false), ["a.rs"]);

        state.active_tab_mut().selected_unstaged = ["a.rs", "b.rs"].map(String::from).into();
        assert_eq!(file_menu_paths(&state, "a.rs", false), ["a.rs", "b.rs"]);
        assert_eq!(file_menu_paths(&state, "s.rs", true), ["s.rs"]);
    }

    /// Addresses of the widget states held in `tree`, to tell whether a
    /// diff kept them or rebuilt them.
    fn state_addrs(tree: &iced::advanced::widget::Tree) -> Vec<*const ()> {
        use iced::advanced::widget::tree;
        let mut addrs = Vec::new();
        if let tree::State::Some(state) = &tree.state {
            addrs.push(std::ptr::from_ref::<dyn std::any::Any>(&**state).cast::<()>());
        }
        for child in &tree.children {
            addrs.extend(state_addrs(child));
        }
        addrs
    }

    /// A tab with a repository and one changed file, shown in `layout`.
    fn repo_state(layout: LayoutStyle) -> GitKraft {
        let mut state = GitKraft::new();
        state.layout_style = layout;
        let tab = state.active_tab_mut();
        tab.repo_path = Some("/tmp/fake-repo-for-test".into());
        tab.unstaged_changes = vec![entry("a.rs")];
        state
    }

    /// Whether `change` leaves every widget state of `state`'s window in
    /// place, as with the Changes list's scroll offset when a context menu
    /// opens.
    fn keeps_widget_state(mut state: GitKraft, change: impl FnOnce(&mut GitKraft)) -> bool {
        use iced::advanced::widget::Tree;
        let mut tree = Tree::new(state.view());
        let before = state_addrs(&tree);
        assert!(!before.is_empty());
        change(&mut state);
        tree.diff(state.view());
        let after = state_addrs(&tree);
        before.iter().all(|addr| after.contains(addr))
    }

    #[test]
    fn overlays_and_banners_keep_the_widget_state_under_them() {
        for layout in [LayoutStyle::Classic, LayoutStyle::GitHubDesktop] {
            let keeps = |change: fn(&mut GitKraft)| keeps_widget_state(repo_state(layout), change);
            assert!(keeps(|s| {
                s.open_context_menu(crate::state::ContextMenu::UnstagedFile {
                    path: "a.rs".into(),
                });
            }));
            assert!(keeps(|s| s.search_visible = true));
            assert!(keeps(|s| s.show_about = true));
            assert!(keeps(|s| s.branch_sheet_open = true));
            assert!(keeps(|s| s.show_ai_settings = true));
            assert!(keeps(|s| {
                s.active_tab_mut().error_message = Some("boom".into());
            }));
            assert!(keeps(|s| {
                s.active_tab_mut().pending_delete_file = Some("a.rs".into());
            }));
            assert!(keeps(|s| {
                s.active_tab_mut().pending_discard = vec!["a.rs".into()];
            }));
            assert!(keeps(|s| {
                s.active_tab_mut().pending_untrack = vec!["a.rs".into()];
            }));
        }
        assert!(keeps_widget_state(
            repo_state(LayoutStyle::GitHubDesktop),
            |s| s.branch_popup_open = true,
        ));
    }

    #[test]
    fn the_error_banner_keeps_the_welcome_screen_state() {
        assert!(keeps_widget_state(GitKraft::new(), |s| {
            s.active_tab_mut().error_message = Some("boom".into());
        }));
    }
}
