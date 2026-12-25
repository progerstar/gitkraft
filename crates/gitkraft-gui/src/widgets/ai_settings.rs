//! Global AI settings opened from the tab bar, with or without a repository.

use iced::widget::{
    Space, button, checkbox, column, container, mouse_area, pick_list, row, text, text_input,
};
use iced::{Alignment, Element, Length};

use crate::message::Message;
use crate::state::GitKraft;
use crate::theme;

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
        content = content.push(api_settings(state)).push(
            text(
                "The model gets the staged diff and may request tracked file contents and recent \
                 commits using read-only tools.",
            )
            .size(12)
            .color(c.muted),
        );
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
        .max_width(520)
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
    use gitkraft_hub::agent_watch::HarnessKind;
    use gitkraft_hub::assistant::{Agent, Item};

    let c = state.colors();
    let preset = crate::features::commits::update::current_preset(&state.ai_choice);
    let items: Vec<Item> =
        gitkraft_hub::assistant::catalog(Some(state.ai_found.as_deref().unwrap_or(&[])), true);
    let harness = state
        .ai_choice
        .harness
        .as_deref()
        .and_then(HarnessKind::parse)
        .filter(|h| *h != HarnessKind::Builtin);
    let agent = harness.map_or(Agent::Provider(preset), Agent::Harness);
    let current = items
        .iter()
        .find(|i| i.agent == agent)
        .cloned()
        .unwrap_or(Item {
            agent,
            ready: false,
        });

    let refresh = button(
        text(if state.ai_discovering {
            "Looking\u{2026}"
        } else {
            "Refresh"
        })
        .size(12),
    )
    .padding([4, 10])
    .style(theme::toolbar_button)
    .on_press_maybe((!state.ai_discovering).then_some(Message::AiDiscover));

    let provider_row = row![
        pick_list(items, Some(current.clone()), |i: Item| {
            Message::AiAgentPicked(i.agent)
        })
        .text_size(12)
        .width(Length::Fill),
        refresh,
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let status_hint: Element<'_, Message> = if let Some(d) = &state.ai_device {
        text(format!(
            "Enter {} at {} (copied). Waiting for you to approve\u{2026}",
            d.user_code, d.verification_uri
        ))
        .size(11)
        .color(c.accent)
        .into()
    } else if !current.ready && state.ai_found.is_some() {
        text(if harness.is_some() {
            "Not installed: it must be on your PATH."
        } else if preset.is_login() {
            "Not signed in: use Sign in."
        } else if preset.is_local() {
            "Not running on this machine."
        } else {
            "Not set up: use Get key, paste it and Save key."
        })
        .size(11)
        .color(c.muted)
        .into()
    } else {
        Space::new().height(0).into()
    };

    let mut settings = column![provider_row, status_hint].spacing(10);

    if harness.is_some() {
        let harness_model = state.ai_choice.harness_model.clone().unwrap_or_default();
        let harness_hint = gitkraft_hub::assistant::pi_default_model()
            .filter(|_| harness == Some(HarnessKind::Pi))
            .map_or_else(
                || "the harness's own model".to_string(),
                |m| format!("default: {m}"),
            );
        settings = settings.push(
            row![
                text("Model").size(12).color(c.muted),
                text_input(&harness_hint, &harness_model)
                    .on_input(Message::AiModelInput)
                    .size(12)
                    .width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    } else {
        let options: Vec<String> = state
            .ai_found
            .iter()
            .flatten()
            .filter(|f| gitkraft_hub::ai::Preset::of_url(&f.base_url) == Some(preset))
            .flat_map(|f| f.models.clone())
            .collect();
        let current_model = state
            .ai_choice
            .model
            .clone()
            .or_else(|| (!preset.model.is_empty()).then(|| preset.model.to_string()));
        let model_default = if preset.model.is_empty() {
            "or type a model"
        } else {
            preset.model
        };
        if current.ready && !options.is_empty() {
            settings = settings.push(
                row![
                    pick_list(options, current_model, Message::AiDefaultModel)
                        .placeholder("Default model")
                        .text_size(12)
                        .width(Length::FillPortion(2)),
                    text_input(
                        "or type a model",
                        state.ai_choice.model.as_deref().unwrap_or("")
                    )
                    .on_input(Message::AiModelInput)
                    .size(12)
                    .width(Length::FillPortion(1)),
                ]
                .spacing(6),
            );
        } else {
            settings = settings.push(
                row![
                    text("Model").size(12).color(c.muted),
                    text_input(
                        model_default,
                        state.ai_choice.model.as_deref().unwrap_or("")
                    )
                    .on_input(Message::AiModelInput)
                    .size(12)
                    .width(Length::Fill),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }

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
                .spacing(6),
            );
        }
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
