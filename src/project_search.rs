use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

use eframe::egui::{self, RichText, ScrollArea, Ui};
use elegance::Theme;

use crate::{assistant::Conversation, project_files};

type Matches = Vec<(PathBuf, String)>;

#[derive(Default)]
pub struct FileMatches {
    last: Option<(PathBuf, String)>,
    entries: Matches,
    pending: Option<mpsc::Receiver<(PathBuf, String, Matches)>>,
}

impl FileMatches {
    fn collect(&mut self, ui: &Ui, folder: Option<&Path>, query: &str) -> bool {
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok((folder, query, entries)) => {
                    self.pending = None;
                    self.last = Some((folder, query));
                    self.entries = entries;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
            }
        }
        let Some(folder) = folder else {
            return false;
        };
        if self
            .last
            .as_ref()
            .is_some_and(|(old_folder, old_query)| old_folder == folder && old_query == query)
        {
            return false;
        }
        if self.pending.is_none() {
            let folder = folder.to_path_buf();
            let query = query.to_owned();
            let (sender, receiver) = mpsc::channel();
            self.pending = Some(receiver);
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let entries = project_files::search(&folder, &query);
                let _ = sender.send((folder, query, entries));
                ctx.request_repaint();
            });
        }
        true
    }
}
pub enum Target {
    Model,
    Script,
    Conversation(usize),
    File(PathBuf),
}

pub fn show(
    ui: &mut Ui,
    query: &mut String,
    request_focus: bool,
    model: &str,
    python: &str,
    conversations: &[Conversation],
    folder: Option<&Path>,
    files: &mut FileMatches,
) -> Option<Target> {
    let muted = Theme::current(ui.ctx()).palette.text_muted;
    ui.add_space(12.0);
    ui.label(RichText::new("Find in Project").size(20.0).strong());
    let input = ui.add(
        egui::TextEdit::singleline(query)
            .hint_text("Search model, Python, conversations, and files")
            .desired_width(ui.available_width().min(500.0)),
    );
    if request_focus {
        input.request_focus();
    }
    ui.add_space(8.0);
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        ui.label(RichText::new("Enter a term to find it across this project.").color(muted));
        return None;
    }
    let searching = files.collect(ui, folder, &query);
    let mut selected = None;
    let mut shown = 0;
    ScrollArea::vertical()
        .id_salt("project search results")
        .show(ui, |ui| {
            for (title, source, target) in [
                ("Model source", model, Target::Model),
                ("Python script", python, Target::Script),
            ] {
                if let Some(matching) = excerpt(source, &query) {
                    shown += 1;
                    if row(ui, title, &matching) {
                        selected = Some(target);
                    }
                }
            }
            for (index, chat) in conversations.iter().enumerate() {
                let matching = chat
                    .messages
                    .iter()
                    .find_map(|msg| excerpt(&msg.text, &query))
                    .or_else(|| excerpt(&chat.title, &query));
                if let Some(matching) = matching {
                    shown += 1;
                    if row(ui, &format!("Conversation · {}", chat.title), &matching) {
                        selected = Some(Target::Conversation(index));
                    }
                }
            }
            if searching {
                ui.label(RichText::new("Searching files…").color(muted));
            } else if folder.is_some() {
                for (file, matching) in &files.entries {
                    shown += 1;
                    if row(ui, &file.to_string_lossy(), matching) {
                        selected = Some(Target::File(file.clone()));
                    }
                }
            }
            if shown == 0 && !searching {
                ui.label(RichText::new("No matching project content.").color(muted));
            }
        });
    selected
}

fn row(ui: &mut Ui, name: &str, content: &str) -> bool {
    let label = ui.add(
        egui::Button::new(name)
            .truncate()
            .frame_when_inactive(false),
    );
    ui.add(
        egui::Label::new(
            RichText::new(content)
                .size(12.0)
                .color(Theme::current(ui.ctx()).palette.text_muted),
        )
        .truncate(),
    );
    ui.separator();
    label.clicked()
}

pub fn excerpt(content: &str, query: &str) -> Option<String> {
    let line = content
        .lines()
        .find(|line| line.to_lowercase().contains(query))?
        .trim();
    if line.chars().count() <= 190 {
        return Some(line.to_owned());
    }
    let lowered = line.to_lowercase();
    let byte = lowered.find(query).unwrap_or(0);
    let start = lowered[..byte].chars().count().saturating_sub(50);
    Some(format!(
        "{}{}…",
        if start > 0 { "…" } else { "" },
        line.chars().skip(start).take(185).collect::<String>()
    ))
}
