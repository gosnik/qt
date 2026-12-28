use std::{ops::Range, rc::Rc, sync::Arc};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qt_core::Engine;
use qt_core::ssh::{RemoteFolders, SshConnection};

type ChooseFolder = Rc<dyn Fn(String, &mut Window, &mut App)>;

pub(super) struct RemoteFolderPicker {
    on_choose: ChooseFolder,
    engine: Engine,
    connection: Arc<SshConnection>,
    folders: Option<RemoteFolders>,
    request: Option<Task<()>>,
    error: Option<String>,
    scroll: UniformListScrollHandle,
}

impl RemoteFolderPicker {
    pub(super) fn open(
        engine: Engine,
        connection: Arc<SshConnection>,
        initial_path: String,
        on_choose: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let picker = cx.new(|_| Self {
            on_choose: Rc::new(on_choose),
            engine,
            connection,
            folders: None,
            request: None,
            error: None,
            scroll: UniformListScrollHandle::new(),
        });
        picker.update(cx, |picker, cx| picker.load(initial_path, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            let enter_picker = picker.clone();
            dialog
                .title("Browse remote folders")
                .w(px(560.))
                .on_ok(move |_, window, cx| {
                    enter_picker.update(cx, |picker, cx| picker.choose(window, cx))
                })
                .child(picker.clone())
        });
    }

    fn selection(&self) -> Option<&str> {
        if self.request.is_some() {
            return None;
        }
        self.folders.as_ref().map(|folders| folders.path.as_str())
    }

    fn choose(&self, window: &mut Window, cx: &mut App) -> bool {
        if let Some(path) = self.selection() {
            (self.on_choose)(path.to_string(), window, cx);
            true
        } else {
            false
        }
    }

    fn load(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.request.is_some() {
            return;
        }
        self.error = None;
        let connection = self.connection.clone();
        let listing = self
            .engine
            .spawn(async move { connection.list_folders(&path).await });
        self.request = Some(cx.spawn_in(window, async move |picker, cx| {
            let result = listing.await;
            let _ = picker.update(cx, |picker, cx| {
                picker.request = None;
                match result {
                    Ok(Ok(folders)) => {
                        picker.folders = Some(folders);
                        picker.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    Ok(Err(error)) => {
                        picker.error = Some(format!("Could not list remote folders: {error:#}"));
                    }
                    Err(error) => {
                        picker.error =
                            Some(format!("Remote folder request ended unexpectedly: {error}"));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for RemoteFolderPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let path = self
            .folders
            .as_ref()
            .map_or("", |folders| folders.path.as_str());
        let count = self
            .folders
            .as_ref()
            .map_or(0, |folders| folders.directories.len());
        let loading = self.request.is_some();
        let list_height = px(320.).min(window.viewport_size().height * 0.45);
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("remote-folder-parent")
                            .icon(IconName::ArrowUp)
                            .label("Up")
                            .small()
                            .disabled(loading || path.is_empty() || path == "/")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(folders) = &this.folders
                                    && let Some((parent, _)) = folders.path.rsplit_once('/')
                                {
                                    let parent = if parent.is_empty() { "/" } else { parent };
                                    this.load(parent.to_string(), window, cx);
                                }
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(path.to_string()),
                    ),
            )
            .child(
                div()
                    .relative()
                    .h(list_height)
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .when(count > 0, |el| {
                        let list = uniform_list(
                            "remote-folder-list",
                            count,
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                let Some(folders) = &this.folders else {
                                    return Vec::new();
                                };
                                range
                                    .filter_map(|index| {
                                        let name = folders.directories.get(index)?.clone();
                                        let path = format!(
                                            "{}/{}",
                                            folders.path.trim_end_matches('/'),
                                            name
                                        );
                                        Some(
                                            div().px_1().pr_3().child(
                                                Button::new(("remote-folder", index))
                                                    .label(name)
                                                    .icon(IconName::Folder)
                                                    .w_full()
                                                    .justify_start()
                                                    .small()
                                                    .ghost()
                                                    .disabled(this.request.is_some())
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.load(path.clone(), window, cx)
                                                        },
                                                    )),
                                            ),
                                        )
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .size_full();
                        el.child(list)
                            .child(Scrollbar::vertical(&self.scroll).mode(ScrollbarMode::Always))
                    })
                    .when(count == 0, |el| {
                        el.child(
                            div()
                                .p_3()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(if loading {
                                    "Loading folders…"
                                } else if self.folders.is_some() {
                                    "No subfolders"
                                } else {
                                    "No folders loaded"
                                }),
                        )
                    }),
            )
            .when(loading && count > 0, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Loading folders…"),
                )
            })
            .when_some(self.error.clone(), |el, error| {
                el.child(div().text_sm().text_color(theme.danger).child(error))
            })
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("remote-folder-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("remote-folder-choose")
                            .label("Use this folder")
                            .primary()
                            .disabled(self.selection().is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.choose(window, cx) {
                                    window.close_dialog(cx);
                                }
                            })),
                    ),
            )
    }
}
