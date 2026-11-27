use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use eframe::egui::{self, Context, Frame, RichText, ScrollArea, Ui};
use elegance::{Accent, Button, Theme};

use crate::assistant::{self, Conversation, Message, Preferences, Role};

enum Update {
    Text(String),
    Finished(Result<(), String>),
    Models(Result<Vec<String>, String>),
}

pub struct Action {
    pub changed: bool,
    pub proposal: Option<String>,
}

pub struct AssistantView {
    pub conversations: Vec<Conversation>,
    active: usize,
    prompt: String,
    preferences: Preferences,
    preferences_path: PathBuf,
    key: String,
    settings: bool,
    include_source: bool,
    models: Vec<String>,
    requesting_models: bool,
    pending: Option<(Arc<AtomicBool>, usize)>,
    live: String,
    status: String,
    failure: bool,
    tx: mpsc::Sender<Update>,
    rx: mpsc::Receiver<Update>,
}

impl AssistantView {
    pub fn new(preferences_path: PathBuf) -> Self {
        let preferences = fs::read(&preferences_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        Self {
            conversations: Vec::new(),
            active: 0,
            prompt: String::new(),
            preferences,
            preferences_path,
            key: String::new(),
            settings: false,
            include_source: false,
            models: Vec::new(),
            requesting_models: false,
            pending: None,
            live: String::new(),
            status: String::new(),
            failure: false,
            tx,
            rx,
        }
    }

    pub fn attach(&mut self, conversations: Vec<Conversation>) {
        if let Some((cancel, _)) = self.pending.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        let (tx, rx) = mpsc::channel();
        self.tx = tx;
        self.rx = rx;
        self.requesting_models = false;
        self.active = 0;
        self.conversations = conversations;
        self.prompt.clear();
        self.live.clear();
        self.status.clear();
    }

    pub fn select(&mut self, index: usize) {
        if self.pending.is_none() && index < self.conversations.len() {
            self.active = index;
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(update) = self.rx.try_recv() {
            match update {
                Update::Text(piece) => self.live.push_str(&piece),
                Update::Finished(result) => {
                    let job = self.pending.take();
                    let text = std::mem::take(&mut self.live);
                    let stopped = job
                        .as_ref()
                        .is_some_and(|(cancel, _)| cancel.load(Ordering::Relaxed));
                    if let Some((_, index)) = job
                        && let Some(chat) = self.conversations.get_mut(index)
                        && !text.trim().is_empty()
                    {
                        chat.messages.push(Message {
                            role: Role::Assistant,
                            text,
                        });
                        changed = true;
                    }
                    match result {
                        Ok(()) => self.feedback(Ok(if stopped {
                            "Stopped receiving the response."
                        } else {
                            ""
                        }
                        .into())),
                        Err(error) => self.feedback(Err(error)),
                    }
                }
                Update::Models(result) => {
                    self.requesting_models = false;
                    match result {
                        Ok(models) => {
                            self.models = models;
                            if self.preferences.model.trim().is_empty() && self.models.len() == 1 {
                                self.preferences.model = self.models[0].clone();
                            }
                            self.feedback(Ok(if self.models.is_empty() {
                                "The endpoint returned no models."
                            } else {
                                "Connection verified."
                            }
                            .into()));
                        }
                        Err(error) => self.feedback(Err(error)),
                    }
                }
            }
        }
        changed
    }

    pub fn show(&mut self, ui: &mut Ui, source: Option<&str>, summary: Option<&str>) -> Action {
        let palette = Theme::current(ui.ctx()).palette;
        let idle = self.pending.is_none();
        let mut action = Action {
            changed: false,
            proposal: None,
        };
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Assistant").size(18.0).strong());
            if !self.conversations.is_empty() {
                let label =
                    &self.conversations[self.active.min(self.conversations.len() - 1)].title;
                ui.add_enabled_ui(idle, |ui| {
                    egui::ComboBox::from_id_salt("project conversations")
                        .width(155.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for (index, chat) in self.conversations.iter().enumerate() {
                                ui.selectable_value(&mut self.active, index, &chat.title);
                            }
                        });
                });
            }
            if ui
                .add_enabled(idle, egui::Button::new("New conversation"))
                .clicked()
            {
                self.conversations.push(Conversation {
                    title: "New conversation".into(),
                    messages: Vec::new(),
                });
                self.active = self.conversations.len() - 1;
                action.changed = true;
            }
            if ui
                .button(if self.settings {
                    "Done"
                } else {
                    "Connection settings"
                })
                .clicked()
            {
                self.settings = !self.settings;
            }
            if let Some(chat) = self.conversations.get(self.active)
                && ui.button("Export Markdown…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Markdown", &["md"])
                    .set_file_name("conversation.md")
                    .save_file()
            {
                let transcript = markdown(chat);
                self.feedback(
                    fs::write(&path, transcript)
                        .map(|()| format!("Saved {}", path.display()))
                        .map_err(|error| error.to_string()),
                );
            }
        });
        if self.settings {
            self.connection(ui);
        } else {
            let label = if self.preferences.model.is_empty() {
                "Choose a model in Connection settings."
            } else {
                &self.preferences.model
            };
            ui.label(RichText::new(label).size(12.0).color(palette.text_muted))
                .on_hover_text(&self.preferences.endpoint);
        }
        ui.separator();

        let reserved = if self.status.is_empty() { 132.0 } else { 153.0 };
        let height = (ui.available_height() - reserved).max(112.0);
        ScrollArea::vertical().id_salt(("assistant transcript", self.active)).stick_to_bottom(true)
            .auto_shrink([false, false]).max_height(height).show(ui, |ui| {
                ui.set_max_width(810.0);
                let has_chat = self.conversations.get(self.active).is_some_and(|chat| !chat.messages.is_empty());
                if !has_chat && idle {
                    ui.add_space(14.0);
                    ui.label(RichText::new("Ask about your model").size(21.0));
                    ui.label("Explain a reaction, discuss a solver result, or draft a change to the model source.");
                }
                if let Some(chat) = self.conversations.get(self.active) {
                    for message in &chat.messages {
                        message_view(ui, message.role, &message.text);
                    }
                    if idle && let Some(proposal) = chat.messages.last().and_then(|msg| {
                        matches!(msg.role, Role::Assistant).then(|| assistant::proposed_model(&msg.text)).flatten()
                    }) {
                        let text = proposal.to_owned();
                        if ui.button("Review proposed model in source editor").clicked() {
                            action.proposal = Some(text);
                        }
                    }
                }
                if !self.live.is_empty() {
                    message_view(ui, Role::Assistant, &self.live);
                } else if !idle { ui.label("Waiting for a response…"); }
            });
        ui.separator();
        ui.add(
            egui::TextEdit::multiline(&mut self.prompt)
                .hint_text("Ask about the model or describe a change")
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(source.is_some(), egui::Checkbox::new(&mut self.include_source, "Include model source and last-run summary"))
                .on_hover_text("When enabled, this context goes to the configured assistant endpoint along with this conversation.");
            let sendable = idle && !self.prompt.trim().is_empty() && !self.preferences.model.trim().is_empty();
            if ui.add(Button::new("Send").accent(Accent::Blue).enabled(sendable)).clicked() {
                self.send(ui.ctx(), source, summary);
                action.changed = true;
            }
            if let Some((cancel, _)) = &self.pending && ui.button("Stop").clicked() {
                cancel.store(true, Ordering::Relaxed);
                self.status = "Stopping…".into();
                self.failure = false;
            }
        });
        if !self.status.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(&self.status)
                        .size(12.0)
                        .color(if self.failure {
                            palette.danger
                        } else {
                            palette.text_muted
                        }),
                )
                .truncate(),
            )
            .on_hover_text(&self.status);
        }
        action
    }

    fn connection(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        let palette = Theme::current(ui.ctx()).palette;
        Frame::new()
            .fill(palette.card)
            .inner_margin(11)
            .show(ui, |ui| {
                egui::Grid::new("Assistant connection")
                    .num_columns(2)
                    .spacing([10.0, 7.0])
                    .show(ui, |ui| {
                        ui.label("Server URL");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.preferences.endpoint)
                                .desired_width(330.0),
                        );
                        ui.end_row();
                        ui.label("Model ID");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.preferences.model)
                                    .hint_text("Choose or enter a model ID")
                                    .desired_width(230.0),
                            );
                            if !self.models.is_empty() {
                                egui::ComboBox::from_id_salt("available assistant models")
                                    .selected_text("Discovered models")
                                    .show_ui(ui, |ui| {
                                        for name in &self.models {
                                            ui.selectable_value(
                                                &mut self.preferences.model,
                                                name.clone(),
                                                name,
                                            );
                                        }
                                    });
                            }
                        });
                        ui.end_row();
                        ui.label("API key");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.key)
                                .password(true)
                                .hint_text("Optional for local models")
                                .desired_width(330.0),
                        );
                        ui.end_row();
                    });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.requesting_models, egui::Button::new("List models"))
                        .clicked()
                    {
                        self.requesting_models = true;
                        self.feedback(Ok("Checking connection…".into()));
                        let tx = self.tx.clone();
                        let ctx = ui.ctx().clone();
                        let endpoint = self.preferences.endpoint.clone();
                        let key = self.key.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(Update::Models(assistant::models(&endpoint, &key)));
                            ctx.request_repaint();
                        });
                    }
                    if ui.button("Save settings").clicked() {
                        let result = save_preferences(&self.preferences_path, &self.preferences);
                        self.feedback(
                            result
                                .map(|()| "Connection settings saved.".into())
                                .map_err(|error| error.to_string()),
                        );
                        self.settings = self.failure;
                    }
                    ui.label(
                        RichText::new("The key is kept for this app session.")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                });
            });
    }

    fn send(&mut self, ctx: &Context, source: Option<&str>, summary: Option<&str>) {
        if self.conversations.is_empty() {
            self.conversations.push(Conversation::default());
        }
        let Some(conversation) = self.conversations.get_mut(self.active) else {
            return;
        };
        let question = std::mem::take(&mut self.prompt);
        if conversation.messages.is_empty() {
            conversation.title = question.trim().chars().take(42).collect();
        }
        conversation.messages.push(Message {
            role: Role::User,
            text: question,
        });
        let request = assistant::Request {
            prefs: self.preferences.clone(),
            key: self.key.clone(),
            messages: conversation.messages.clone(),
            source: if self.include_source {
                source.map(str::to_owned)
            } else {
                None
            },
            result_context: if self.include_source {
                summary.map(str::to_owned)
            } else {
                None
            },
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending = Some((cancel.clone(), self.active));
        self.feedback(Ok(String::new()));
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = assistant::complete(request, &cancel, |text| {
                let _ = tx.send(Update::Text(text.to_owned()));
                ctx.request_repaint();
            });
            let _ = tx.send(Update::Finished(result));
            ctx.request_repaint();
        });
    }

    fn feedback(&mut self, status: Result<String, String>) {
        self.failure = status.is_err();
        self.status = status.unwrap_or_else(|error| error);
    }
}

fn message_view(ui: &mut Ui, role: Role, text: &str) {
    let palette = Theme::current(ui.ctx()).palette;
    ui.add_space(9.0);
    ui.label(
        RichText::new(match role {
            Role::User => "You",
            Role::Assistant => "Assistant",
        })
        .strong()
        .color(palette.text_muted),
    );
    Frame::new()
        .fill(match role {
            Role::User => palette.card,
            Role::Assistant => palette.bg,
        })
        .inner_margin(8)
        .show(ui, |ui| {
            ui.add(egui::Label::new(text).wrap().selectable(true));
        });
}

fn markdown(chat: &Conversation) -> String {
    let mut body = format!("# {}\n\n", chat.title.replace('\n', " "));
    for message in &chat.messages {
        let role = match message.role {
            Role::User => "You",
            Role::Assistant => "Assistant",
        };
        body.push_str(&format!("## {role}\n\n{}\n\n", message.text));
    }
    body
}

fn save_preferences(path: &Path, preferences: &Preferences) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing preferences folder"))?;
    fs::create_dir_all(parent)?;
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(pending.as_file_mut(), preferences)?;
    pending.flush()?;
    pending.persist(path)?;
    Ok(())
}
