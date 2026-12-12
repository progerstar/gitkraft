//! Global AI settings opened from the tab bar, with or without a repository.

use iced::widget::{
    Space, button, checkbox, column, container, mouse_area, pick_list, row, text, text_input,
};
use iced::{Element, Length};

use crate::message::Message;
use crate::state::GitKraft;
use crate::theme;

/// One model on offer, shown as "model · where".
#[derive(Debug, Clone, PartialEq, Eq)]
struct FoundModel {
    provider: gitkraft_hub::ai::Provider,
    base_url: String,
    label: String,
    model: String,
}

impl std::fmt::Display for FoundModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} · {}", self.model, self.label)
    }
}

/// Both commit panels have limited height, so keep provider controls in a dialog.
pub(crate) fn view(state: &GitKraft) -> Element<'_, Message> {
    use gitkraft_settings::persistence::CommitMessageBackend;
    let c = state.colors();
    let cli = state.commit_message_backend == CommitMessageBackend::Agent;
    let mut content = column![
        text("Commit AI settings").size(18).color(c.text_primary),
        checkbox(cli)
            .label("Use CLI command instead of API (Codex by default)")
            .on_toggle(Message::AiUseCommand)
            .size(15)
            .text_size(13),
    ]
    .spacing(12);
    if cli {
        content = content.push(
            text("Set commit_message_command in settings.json to use a different command.")
                .size(12)
                .color(c.muted),
        );
    } else {
        content = content.push(api_settings(state)).push(text("The model gets the staged diff and may request tracked file contents and recent commits using read-only tools.").size(12).color(c.muted));
    }
    content = content.push(
        container(
            button(text("Close").size(12))
                .style(theme::toolbar_button)
                .on_press(Message::ToggleAiSettings),
        )
        .align_right(Length::Fill),
    );
    let panel = container(content)
        .width(Length::Fill)
        .max_width(500)
        .padding(20)
        .style(theme::context_menu_style);
    let backdrop = mouse_area(
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .style(theme::backdrop_style),
    )
    .on_press(Message::ToggleAiSettings);
    let centered = container(mouse_area(panel).on_press(Message::Noop)).center(Length::Fill);
    iced::widget::stack![backdrop, centered].into()
}

fn api_settings(state: &GitKraft) -> Element<'_, Message> {
    let c = state.colors();
    let preset = crate::features::commits::update::current_preset(&state.ai_choice);
    let model_default = if preset.model.is_empty() {
        "model name"
    } else {
        preset.model
    };
    let found: Vec<FoundModel> = state
        .ai_found
        .iter()
        .flatten()
        .flat_map(|f| {
            f.models.iter().map(|m| FoundModel {
                provider: f.provider,
                base_url: f.base_url.clone(),
                label: f.label.clone(),
                model: m.clone(),
            })
        })
        .collect();
    let selected = found
        .iter()
        .find(|c| {
            state.ai_choice.model.as_deref() == Some(c.model.as_str())
                && state.ai_choice.base_url.as_deref() == Some(c.base_url.as_str())
        })
        .cloned();
    let find_row = row![
        button(
            text(if state.ai_discovering {
                "Looking…"
            } else {
                "Find models"
            })
            .size(11)
        )
        .padding([2, 8])
        .style(theme::toolbar_button)
        .on_press_maybe((!state.ai_discovering).then_some(Message::AiDiscover)),
        pick_list(found, selected, |c: FoundModel| Message::AiModelPicked(
            c.provider, c.base_url, c.model
        ))
        .placeholder("Available models")
        .text_size(11)
        .width(Length::Fill),
    ]
    .spacing(4);
    let none_found = state.ai_found.as_ref().is_some_and(Vec::is_empty);
    let mut settings = column![
        find_row,
        if let Some(d) = &state.ai_device {
            Element::from(
                text(format!(
                    "Enter {} at {} (copied). Waiting for you to approve…",
                    d.user_code, d.verification_uri
                ))
                .size(11)
                .color(c.accent),
            )
        } else if none_found {
            Element::from(
                text(
                    "No models found. Pick a provider, use Get key, paste it and Save key \
                     or sign in to Copilot, or start Ollama / LM Studio.",
                )
                .size(10)
                .color(c.muted),
            )
        } else {
            Space::new().height(0).into()
        },
        row![
            pick_list(
                gitkraft_hub::ai::Preset::ALL,
                Some(preset),
                Message::AiPresetPicked
            )
            .text_size(11)
            .width(Length::Shrink),
            text_input(
                model_default,
                state.ai_choice.model.as_deref().unwrap_or("")
            )
            .on_input(Message::AiModelInput)
            .size(11)
            .width(Length::Fill),
        ]
        .spacing(4),
    ]
    .spacing(10);
    if preset.is_login() {
        settings = settings.push(
            button(text("Sign in with GitHub Copilot").size(12))
                .style(theme::toolbar_button)
                .on_press_maybe(state.ai_device.is_none().then_some(Message::AiSignIn)),
        );
    } else if preset.needs_key_page() {
        settings = settings.push(
            row![
                text_input("API key (stored in the keyring)", &state.ai_key_input)
                    .secure(true)
                    .on_input(Message::AiKeyInput)
                    .on_submit(Message::AiSaveKey)
                    .size(12)
                    .width(Length::Fill),
                button(text("Get key").size(12))
                    .style(theme::toolbar_button)
                    .on_press(Message::AiGetKey),
                button(text("Save key").size(12))
                    .style(theme::toolbar_button)
                    .on_press_maybe(
                        (!state.ai_key_input.trim().is_empty()).then_some(Message::AiSaveKey)
                    ),
            ]
            .spacing(4),
        );
    }
    settings.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_open_without_a_repository_and_clear_unsaved_input_on_dismissal() {
        let mut state = GitKraft::new();
        assert!(!state.has_repo());
        for dismiss in [Message::ToggleAiSettings, Message::CloseFileBlame] {
            let _ = state.update(Message::ToggleAiSettings);
            assert!(state.show_ai_settings);
            let _ = state.view();
            let _ = state.update(Message::AiKeyInput("unsaved".into()));
            let _ = state.update(dismiss);
            assert!(!state.show_ai_settings);
            assert!(state.ai_key_input.is_empty());
        }
    }
}
