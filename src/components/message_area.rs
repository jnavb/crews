use iced::keyboard::{self, Modifiers, key};
use crate::completion::CompletionList;
use crate::draft::{Draft, DraftReply, SpanHighlighter};
use iced::widget::text_editor::{Binding, KeyPress, Motion, Status};
use crate::widgets::click_area::click_area;
use crate::widgets::code_boxes::code_boxes;
use iced::widget::{
    column, container, image, rich_text, row, space, span, stack, text, text_editor,
    text_input, tooltip,
};
use iced::{Alignment, Border, ContentFit, Element, Font, Length, Padding, border, font, padding};
use indexmap::IndexMap;

use crate::components::emoji_picker::c_emoji_picker;
use crate::components::toooltip::{c_tooltip, c_tooltip_shortcut};
use crate::types::{Emoji, MessageAreaAction};
use crate::widgets::anchored_overlay::anchored_overlay;
use crate::{Message, Page};
use crate::attachments::{self, DraftAttachments, DraftFile, DraftImage};
use crate::{shortcuts, style};

pub fn c_message_area<'a>(
    theme: &'a style::Theme,
    message_area_content: &'a Draft,
    draft_attachments: &'a DraftAttachments,
    send_error: Option<&'a str>,
    // Editing a message I sent instead of writing a new one
    editing: bool,
    completion: Option<CompletionList>,
    show_formatting: bool,
    subject_input_content: &Option<String>,
    placeholder: String,
    page: Page,
    message_area_height: &f32,
    show_emoji_picker: &bool,
    search_emojis_input_value: &String,
    emoji_map: &'a IndexMap<String, Emoji>,
    window_size: &(f32, f32),
) -> Element<'a, Message> {
    let has_selection = message_area_content.selection().is_some();
    let completing = completion.is_some();

    let editor = container(code_boxes(
        text_editor(message_area_content.content())
            .id("message_area")
            .highlight_with::<SpanHighlighter>(message_area_content.highlights(theme), |format, _| *format)
            // Shrink measures the text as laid out, so wrapped rows count as lines too. Its min and
            // max bound the text without the padding, yet the editor scrolls within them minus the
            // padding, so the vertical padding sits on the container: 23px + 10px keeps the empty box 33px.
            .height(Length::Shrink)
            .min_height(23)
            .max_height(*message_area_height)
            .padding(padding::horizontal(5))
            .on_action(move |action| Message::MessageAreaEdit(action))
            .key_binding(move |key_press| {
                message_area_key_binding(key_press, has_selection, completing, editing)
            })
            .placeholder(if message_area_content.in_code_block() { "Code".to_string() } else { placeholder })
            .style(|_, _| text_editor::Style {
                background: iced::Color::TRANSPARENT.into(),
                border: border::rounded(4),
                placeholder: theme.colors.demo_text,
                value: theme.colors.text,
                selection: theme.colors.text_selection,
            }),
        message_area_content,
        theme,
    ))
    .padding(padding::vertical(5))
    .style(|_| container::Style {
        background: Some(theme.colors.foreground_alt.into()),
        border: border::rounded(4),
        ..Default::default()
    });
    // The @ or : list floats above the message box instead of pushing the conversation up. The
    // editor sits in the overlay even with the list closed: iced keeps widget state by position in
    // the tree, so wrapping it only while the list shows would reset it, focus included.
    let editor = anchored_overlay(
        editor,
        match completion {
            Some(list) => c_completion_list(theme, list),
            None => space().into(),
        },
        crate::widgets::anchored_overlay::Position::Top,
        (0.0, 4.0),
        true,
        *window_size,
    );

    // From the emoji to the mention button, shown with Aa
    let formatting = row![
        row![
            {
                let content = tooltip(
                    click_area(
                        style::icon(theme, "smile.svg")
                            .width(19)
                            .height(19),
                    )
                    .on_press(Message::ToggleMessageAreaEmojiPicker)
                    .interaction(iced::mouse::Interaction::Pointer),
                    c_tooltip(theme, "Emojis"),
                    tooltip::Position::Top,
                );
                if *show_emoji_picker {
                    container(anchored_overlay(
                        content,
                        c_emoji_picker(
                            theme,
                            search_emojis_input_value,
                            emoji_map,
                            |emoji_id, emoji_unicode| {
                                Message::EmojiPickerSend(emoji_id, emoji_unicode)
                            },
                        ),
                        crate::widgets::anchored_overlay::Position::Top,
                        (0.0, 8.0),
                        true,
                        *window_size,
                    ))
                } else {
                    container(content)
                }
            },
            tooltip(
                click_area(
                    style::icon(theme, "upload.svg")
                        .width(19)
                        .height(19)
                )
                .on_press(Message::UploadFile)
                .interaction(iced::mouse::Interaction::Pointer),
                c_tooltip_shortcut(theme, "Attach Files", "⌘U"),
                tooltip::Position::Top
            )
        ]
        .spacing(8),
        container(
            row![
                row![
                    tooltip(
                        click_area(
                            rich_text![span::<(), Font>("B").font(Font {
                                weight: font::Weight::Bold,
                                ..style::FONT
                            })]
                            .size(20)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Bold
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Bold", "⌘B"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            rich_text![span::<(), Font>("I").font(Font {
                                style: font::Style::Italic,
                                ..style::FONT
                            })]
                            .size(20)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Italic
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Italic", "⌘I"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            rich_text![span::<(), Font>("U").underline(true)]
                                .size(20)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Underline
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip(theme, "Underline"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            rich_text![span::<(), Font>("S").strikethrough(true)]
                                .size(20)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Striketrough
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Strikethrough", "⌘⇧X"),
                        tooltip::Position::Top
                    )
                ]
                .spacing(8),
                row![
                    tooltip(
                        click_area(
                            style::icon(theme, "list.svg")
                                .width(23)
                                .height(23)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::List
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Unordered List", "⌘⇧8"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            style::icon(theme, "list-ordered.svg")
                                .width(23)
                                .height(23)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::OrderedList
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Ordered List", "⌘⇧7"),
                        tooltip::Position::Top
                    )
                ]
                .padding(padding::top(3))
                .spacing(8),
                row![
                    tooltip(
                        click_area(
                            style::icon(theme, "code.svg")
                                .width(23)
                                .height(23)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Code
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Code", "⌘⇧C"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            style::icon(theme, "text-quote.svg")
                                .width(23)
                                .height(23)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Blockquote
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Blockquote", "⌘⇧9"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            style::icon(theme, "link.svg")
                                .width(19)
                                .height(19)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Link
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Link", "⌘⇧U"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            style::icon(theme, "image.svg")
                                .width(19)
                                .height(19)
                        )
                        .on_press(Message::MessageAreaAction(
                            MessageAreaAction::Image
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip(theme, "Image"),
                        tooltip::Position::Top
                    ),
                    tooltip(
                        click_area(
                            style::icon(theme, "at-sign.svg")
                                .width(19)
                                .height(19)
                        )
                        .on_press(Message::MessageAreaAction(MessageAreaAction::Mention))
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip(theme, "Mention"),
                        tooltip::Position::Top
                    )
                ]
                .padding(padding::top(3))
                .spacing(8),
            ]
            .spacing(18)
        )
    ]
    .align_y(Alignment::Center)
    .spacing(28);

    container(
        container(
            column![
                if show_formatting {
                    container(formatting).padding(padding::bottom(10))
                } else {
                    container(space())
                },
                if let Some(subject_input_content) = subject_input_content {
                    container(
                        text_input("Subject", &subject_input_content)
                            .font(Font {
                                weight: font::Weight::Bold,
                                ..style::FONT
                            })
                            .on_input(Message::SubjectInputContentChanged)
                            .padding(6)
                            .style(|_, _| text_input::Style {
                                background: theme.colors.foreground_alt.into(),
                                border: border::rounded(6),
                                icon: theme.colors.not_set,
                                placeholder: theme.colors.demo_text,
                                value: theme.colors.text,
                                selection: theme.colors.text_selection,
                            }),
                    )
                    .padding(padding::vertical(2))
                } else {
                    container(space())
                },
                c_send_error(theme, send_error),
                c_editing(theme, editing),
                c_draft_reply(theme, draft_attachments.reply.as_ref()),
                c_draft_images(theme, &draft_attachments.images),
                c_draft_files(theme, &draft_attachments.files),
                // Aa in the top right corner, beside the first line, shows the formatting buttons.
                // The editor keeps its place either way, so toggling them doesn't reset it.
                row![
                    editor,
                    container(
                        tooltip(
                            click_area(
                                text("Aa")
                                    .size(16)
                                    .color(if show_formatting { theme.colors.text } else { theme.colors.demo_text })
                            )
                            .on_press(Message::ToggleFormatting)
                            .interaction(iced::mouse::Interaction::Pointer),
                            c_tooltip(theme, if show_formatting { "Hide formatting" } else { "Show formatting" }),
                            tooltip::Position::Top
                        )
                    )
                    .padding(padding::top(7))
                ]
                .spacing(8),
                row![
                    container(row![
                        if let Page::Team(_, _) = page {
                            if subject_input_content.is_none() {
                                container(
                                    click_area(
                                        container(
                                            row![
                                                style::icon(theme, "plus.svg")
                                                    .width(19)
                                                    .height(19),
                                                text("Add subject")
                                            ]
                                            .align_y(Alignment::Center)
                                            .spacing(6),
                                        )
                                        .padding(4),
                                    )
                                    .on_press(Message::AddSubject)
                                    .interaction(iced::mouse::Interaction::Pointer),
                                )
                            } else {
                                container(
                                    click_area(
                                        container(
                                            row![
                                                style::icon(theme, "minus.svg")
                                                    .width(19)
                                                    .height(19),
                                                text("Remove Subject")
                                                    .color(theme.colors.demo_text)
                                            ]
                                            .align_y(Alignment::Center)
                                            .spacing(6),
                                        )
                                        .padding(4),
                                    )
                                    .on_press(Message::RemoveSubject)
                                    .interaction(iced::mouse::Interaction::Pointer),
                                )
                            }
                        } else {
                            container(space())
                        },
                        if let Page::Team(_, _) = page {
                            space().width(12)
                        } else {
                            space()
                        },
                    ])
                    .align_right(Length::Fill)
                ]
                .align_y(Alignment::Center)
            ]
            // Without the buttons the box is little more than its one line
            .padding(if show_formatting {
                Padding { top: 16.0, right: 18.0, bottom: 16.0, left: 18.0 }
            } else {
                Padding { top: 6.0, right: 10.0, bottom: 6.0, left: 10.0 }
            }),
        )
        .style(|_| container::Style {
            background: Some(theme.colors.foreground_alt.into()),
            border: Border {
                color: theme.colors.line,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        }),
    )
    .into()
}

const THUMBNAIL_HEIGHT: f32 = 72.0;

// The images going out with the message, each with a button to take it out again
fn c_draft_images<'a>(theme: &'a style::Theme, draft_images: &'a [DraftImage]) -> Element<'a, Message> {
    if draft_images.is_empty() {
        return space().into();
    }

    let thumbnails = draft_images.iter().enumerate().map(|(index, draft_image)| {
        let aspect_ratio = draft_image.width.max(1) as f32 / draft_image.height.max(1) as f32;
        let width = (THUMBNAIL_HEIGHT * aspect_ratio).clamp(40.0, 180.0);

        let remove = tooltip(
            click_area(
                container(style::icon(theme, "x.svg").width(12).height(12))
                    .padding(3)
                    .style(|_| container::Style {
                        background: Some(theme.colors.background.into()),
                        border: border::rounded(10),
                        ..Default::default()
                    }),
            )
            .on_press(Message::RemoveDraftImage(index))
            .interaction(iced::mouse::Interaction::Pointer),
            c_tooltip(theme, "Remove"),
            tooltip::Position::Top,
        );

        stack![
            image(draft_image.handle.clone())
                .width(width)
                .height(THUMBNAIL_HEIGHT)
                .content_fit(ContentFit::Cover)
                .border_radius(6),
            container(remove)
                .width(width)
                .align_right(width)
                .padding(4),
        ]
        .into()
    });

    container(row(thumbnails).spacing(8).wrap())
        .padding(padding::bottom(8))
        .into()
}

// Takes the place of the message box where I can't write
pub fn c_posting_restriction<'a>(theme: &'a style::Theme, restriction: &'static str) -> Element<'a, Message> {
    container(text(restriction).color(theme.colors.demo_text))
        .center_x(Length::Fill)
        .padding([10, 12])
        .style(|_| container::Style {
            background: Some(theme.colors.foreground_alt.into()),
            border: border::rounded(4),
            ..Default::default()
        })
        .into()
}

// The emoji or people the @ or : being typed could become; click or Enter picks one
fn c_completion_list<'a>(theme: &'a style::Theme, list: CompletionList) -> Element<'a, Message> {
    let rows = list.items.into_iter().enumerate().map(|(index, item)| {
        let selected = index == list.selected;
        let glyph: Element<'a, Message> = match item.glyph {
            Some(glyph) => text(glyph).font(style::EMOJI_FONT).size(18).into(),
            None => space().width(0).into(),
        };
        click_area(
            container(
                row![
                    glyph,
                    text(item.label),
                    text(item.detail).color(theme.colors.demo_text).size(13),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            )
            .width(Length::Fill)
            .padding([4, 8])
            .style(move |_| container::Style {
                background: selected.then(|| theme.colors.foreground_surface.into()),
                border: border::rounded(4),
                ..Default::default()
            }),
        )
        .on_press(Message::CompletionAccept(Some(index)))
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
    });

    container(column(rows).spacing(2))
        .width(360)
        .padding(4)
        .style(|_| container::Style {
            background: Some(theme.colors.foreground_alt.into()),
            border: Border {
                color: theme.colors.line,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        })
        .into()
}

// The message being replied to, with an x to stop replying
fn c_draft_reply<'a>(theme: &'a style::Theme, reply: Option<&'a DraftReply>) -> Element<'a, Message> {
    let Some(reply) = reply else {
        return space().into();
    };

    container(
        container(
            row![
                style::icon(theme, "reply.svg").width(16).height(16),
                column![
                    text(&reply.sender_name).size(13).color(theme.colors.demo_text),
                    text(&reply.preview).size(13).wrapping(text::Wrapping::None),
                ]
                .width(Length::Fill)
                .spacing(2),
                click_area(style::icon(theme, "x.svg").width(12).height(12))
                    .on_press(Message::RemoveDraftReply)
                    .interaction(iced::mouse::Interaction::Pointer),
            ]
            .align_y(Alignment::Center)
            .spacing(10),
        )
        .style(|_| container::Style {
            background: Some(theme.colors.foreground_surface.into()),
            border: border::rounded(6),
            ..Default::default()
        })
        .padding([6, 10]),
    )
    .padding(padding::bottom(6))
    .into()
}

// Says the box holds a message I sent, and how to leave it
fn c_editing<'a>(theme: &'a style::Theme, editing: bool) -> Element<'a, Message> {
    if !editing {
        return space().into();
    }

    container(
        container(
            row![
                style::icon(theme, "pencil.svg").width(16).height(16),
                text("Editing message").size(13),
                text("Enter to save, empty to delete, Esc to cancel")
                    .size(13)
                    .color(theme.colors.demo_text)
                    .width(Length::Fill),
                click_area(style::icon(theme, "x.svg").width(12).height(12))
                    .on_press(Message::CancelEdit)
                    .interaction(iced::mouse::Interaction::Pointer),
            ]
            .align_y(Alignment::Center)
            .spacing(10),
        )
        .style(|_| container::Style {
            background: Some(theme.colors.foreground_surface.into()),
            border: border::rounded(6),
            ..Default::default()
        })
        .padding([6, 10]),
    )
    .padding(padding::bottom(6))
    .into()
}

// Why the last message didn't go out; its text and attachments are back in the draft
fn c_send_error<'a>(theme: &'a style::Theme, send_error: Option<&'a str>) -> Element<'a, Message> {
    let Some(send_error) = send_error else {
        return space().into();
    };

    container(
        container(
            row![
                text(send_error).width(Length::Fill),
                click_area(style::icon(theme, "x.svg").width(12).height(12))
                    .on_press(Message::DismissSendError)
                    .interaction(iced::mouse::Interaction::Pointer),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        )
        .style(|_| container::Style {
            background: Some(theme.colors.error.into()),
            border: border::rounded(6),
            ..Default::default()
        })
        .padding([6, 10]),
    )
    .padding(padding::bottom(8))
    .into()
}

// The files going out with the message: name and size, and a button to take each out again
fn c_draft_files<'a>(theme: &'a style::Theme, draft_files: &'a [DraftFile]) -> Element<'a, Message> {
    if draft_files.is_empty() {
        return space().into();
    }

    let chips = draft_files.iter().enumerate().map(|(index, draft_file)| {
        let remove = tooltip(
            click_area(style::icon(theme, "x.svg").width(12).height(12))
                .on_press(Message::RemoveDraftFile(index))
                .interaction(iced::mouse::Interaction::Pointer),
            c_tooltip(theme, "Remove"),
            tooltip::Position::Top,
        );

        container(
            row![
                style::icon(theme, "paperclip.svg").width(16).height(16),
                text(&draft_file.file_name),
                text(attachments::format_size(draft_file.size))
                    .size(12)
                    .color(theme.colors.demo_text),
                remove,
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        )
        .style(|_| container::Style {
            background: Some(theme.colors.foreground_surface.into()),
            border: border::rounded(6),
            ..Default::default()
        })
        .padding([6, 10])
        .into()
    });

    container(row(chips).spacing(8).wrap())
        .padding(padding::bottom(8))
        .into()
}

// Enter sends, picks from the @ or : list, or breaks the line in a code block. Shift+Enter always
// breaks the line and Cmd+Enter always sends. Also adds the deletion shortcuts iced's default
// bindings lack: Cmd+Backspace/Delete removes to the line boundary, Option (Ctrl off macOS) to
// the word boundary. The Slack-style formatting shortcuts come from the shortcuts module.
fn message_area_key_binding(
    key_press: KeyPress,
    has_selection: bool,
    completing: bool,
    editing: bool,
) -> Option<Binding<Message>> {
    if !matches!(key_press.status, Status::Focused { .. }) {
        return None;
    }

    let modifiers = key_press.modifiers;

    // iced's editor has no undo of its own, the draft keeps it
    if modifiers.command() && !modifiers.alt() && key_press.key.to_latin(key_press.physical_key) == Some('z') {
        return Some(Binding::Custom(if modifiers.shift() { Message::Redo } else { Message::Undo }));
    }

    // The keys the @ or : list takes while it's open. update() decides with the draft as it is:
    // `completing` comes from the last render, and keys typed faster than a frame are handled
    // against it, so Enter right after ":sl" could otherwise still send. Escape can't wait for
    // update(), whose worst case with a stale value is unfocusing instead of closing the list.
    // With no list open, update() moves the cursor for the arrows and Tab does nothing.
    let plain = !modifiers.shift() && !modifiers.command() && !modifiers.alt();
    match key_press.key.as_ref() {
        keyboard::Key::Named(key::Named::ArrowUp) if plain => {
            return Some(Binding::Custom(Message::MessageAreaArrow(-1)));
        }
        keyboard::Key::Named(key::Named::ArrowDown) if plain => {
            return Some(Binding::Custom(Message::MessageAreaArrow(1)));
        }
        keyboard::Key::Named(key::Named::Tab) if plain => {
            return Some(Binding::Custom(Message::CompletionAccept(None)));
        }
        keyboard::Key::Named(key::Named::Escape) if completing => {
            return Some(Binding::Custom(Message::CompletionDismiss));
        }
        // Like `completing`, from the last render: Escape right after the Arrow Up that started
        // the edit unfocuses instead
        keyboard::Key::Named(key::Named::Escape) if editing => {
            return Some(Binding::Custom(Message::CancelEdit));
        }
        _ => {}
    }

    match key_press.key.as_ref() {
        keyboard::Key::Named(key::Named::Enter) => {
            return Some(if modifiers.shift() {
                Binding::Enter
            } else if modifiers.command() {
                Binding::Custom(Message::MessageAreaSend)
            } else {
                Binding::Custom(Message::MessageAreaEnter)
            });
        }
        // With a selection these just delete it, which the default binding already does
        keyboard::Key::Named(key::Named::Backspace) if !has_selection => {
            if let Some(motion) = deletion_motion(modifiers, Motion::Home, Motion::WordLeft) {
                return Some(Binding::Sequence(vec![
                    Binding::Select(motion),
                    Binding::Backspace,
                ]));
            }
        }
        keyboard::Key::Named(key::Named::Delete) if !has_selection => {
            if let Some(motion) = deletion_motion(modifiers, Motion::End, Motion::WordRight) {
                return Some(Binding::Sequence(vec![
                    Binding::Select(motion),
                    Binding::Delete,
                ]));
            }
        }
        _ => {}
    }

    // App-wide shortcuts (Cmd+K, Option+arrows, ...) pass through to the keyboard event handler
    if shortcuts::global_shortcut(&key_press.key, key_press.physical_key, modifiers).is_some() {
        return None;
    }

    if let Some(message) =
        shortcuts::composer_shortcut(&key_press.key, key_press.physical_key, modifiers)
    {
        return Some(Binding::Custom(message));
    }

    Binding::from_key_press(key_press)
}

fn deletion_motion(modifiers: Modifiers, line: Motion, word: Motion) -> Option<Motion> {
    if modifiers.macos_command() {
        Some(line)
    } else if modifiers.jump() {
        Some(word)
    } else {
        None
    }
}
