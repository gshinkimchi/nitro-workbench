use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};

use eframe::egui::{self, Align, Layout, RichText, ScrollArea, TextEdit, Ui};
use serde::Deserialize;

const PREVIEW_LIMIT: u64 = 512 * 1024;

#[derive(Default)]
pub struct FilesView {
    folder: Option<PathBuf>,
    files: Vec<PathBuf>,
    selection: Option<PathBuf>,
    preview: String,
    text: bool,
    query: String,
    error: Option<String>,
}

pub enum Action {
    EditModel { source: String, path: PathBuf },
    EditPython(PathBuf),
}

impl FilesView {
    pub fn show(&mut self, ui: &mut Ui, folder: Option<PathBuf>) -> Option<Action> {
        let Some(folder) = folder else {
            ui.add_space(18.0);
            ui.label("Save the project to use its Files folder.");
            return None;
        };
        if self.folder.as_ref() != Some(&folder) {
            *self = Self {
                folder: Some(folder.clone()),
                ..Self::default()
            };
            self.refresh();
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Files").size(18.0).strong());
            if ui.button("Add files…").clicked()
                && let Some(paths) = rfd::FileDialog::new().pick_files()
            {
                self.error = paths
                    .iter()
                    .try_for_each(|path| copy_in(path, &folder).map(|_| ()))
                    .err()
                    .map(|error| error.to_string());
                self.refresh();
            }
            if ui.button("Reveal folder").clicked() {
                self.error = fs::create_dir_all(&folder)
                    .and_then(|()| open_path(&folder))
                    .err()
                    .map(|error| error.to_string());
            }
            if ui.button("Refresh").clicked() {
                self.refresh();
            }
        });

        if let Some(error) = &self.error {
            ui.label(error);
        }
        ui.add_space(9.0);
        let mut action = None;
        let max_y = ui.available_height().max(135.0);
        ui.horizontal_top(|ui| {
            let left = ui.available_width().min(250.0).max(190.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left, max_y),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(left);
                    ui.add(
                        TextEdit::singleline(&mut self.query)
                            .hint_text("Find a file")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("project files")
                        .auto_shrink([false, false])
                        .max_height(max_y - 42.0)
                        .show(ui, |ui| {
                            let query = self.query.trim().to_lowercase();
                            let mut chosen = None;
                            let mut has_items = false;
                            for path in &self.files {
                                let label = path.to_string_lossy();
                                if !label.to_lowercase().contains(&query) {
                                    continue;
                                }
                                has_items = true;
                                let selected = self.selection.as_ref() == Some(path);
                                if ui
                                    .add(
                                        egui::Button::selectable(selected, label.as_ref())
                                            .truncate(),
                                    )
                                    .on_hover_text(label.as_ref())
                                    .clicked()
                                {
                                    chosen = Some(path.clone());
                                }
                            }
                            if !has_items {
                                ui.label(if query.is_empty() {
                                    "No project files yet."
                                } else {
                                    "No matching files."
                                });
                            }
                            if let Some(path) = chosen {
                                self.select(&folder, path);
                            }
                        });
                },
            );

            ui.vertical(|ui| {
                ui.set_min_width(ui.available_width());
                if let Some(selected) = &self.selection {
                    let reified = folder.join(selected);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(extension) = selected.extension().and_then(|ext| ext.to_str()) {
                            match extension.to_ascii_lowercase().as_str() {
                                "ant" | "antimony" | "xml" | "sbml" | "txt" if self.text => {
                                    if ui.button("Edit as model source").clicked()
                                        && let Ok(text) = fs::read_to_string(&reified)
                                    {
                                        action = Some(Action::EditModel {
                                            source: text,
                                            path: reified.clone(),
                                        });
                                    }
                                }
                                "py" if self.text => {
                                    if ui.button("Edit in Python").clicked() {
                                        action = Some(Action::EditPython(reified.clone()));
                                    }
                                }
                                _ => {}
                            }
                        }
                        if ui.button("Open file").clicked() {
                            self.error = open_path(&reified).err().map(|error| error.to_string());
                        }
                    });
                    ui.separator();
                    ScrollArea::both()
                        .id_salt("project file preview")
                        .max_height(max_y - 60.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&self.preview).monospace())
                                    .selectable(true),
                            );
                        });
                } else {
                    ui.label("Select a file to preview it.");
                }
            });
        });
        action
    }

    pub fn open_relative(&mut self, folder: PathBuf, relative: PathBuf) {
        if self.folder.as_ref() != Some(&folder) {
            *self = Self {
                folder: Some(folder.clone()),
                ..Self::default()
            };
            self.refresh();
        }
        if self.files.contains(&relative) {
            self.select(&folder, relative);
        }
    }

    fn refresh(&mut self) {
        self.files.clear();
        if let Some(folder) = &self.folder
            && folder.is_dir()
        {
            if let Err(error) = scan(folder, folder, &mut self.files) {
                self.error = Some(error.to_string());
            }
            self.files.sort();
        }
    }

    fn select(&mut self, folder: &Path, path: PathBuf) {
        let real = folder.join(&path);
        let result = fs::File::open(&real).and_then(|file| {
            let mut bytes = Vec::new();
            file.take(PREVIEW_LIMIT + 1).read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        let (mut preview, text) = match result {
            Ok(bytes) if bytes.len() as u64 > PREVIEW_LIMIT => (
                "This file is too large to preview. It can be opened separately.".to_owned(),
                false,
            ),
            Ok(bytes) if !bytes.contains(&0) => String::from_utf8(bytes).map_or_else(
                |_| ("Open this file in its default app.".into(), false),
                |text| (text, true),
            ),
            Ok(_) => ("Open this file in its default app.".into(), false),
            Err(error) => (error.to_string(), false),
        };
        if path == Path::new("session.json") {
            preview = transcript(&preview).unwrap_or(preview);
        }
        self.selection = Some(path);
        self.preview = preview;
        self.text = text;
    }
}

pub fn search(root: &Path, query: &str) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    if !root.is_dir() || scan(root, root, &mut files).is_err() {
        return Vec::new();
    }
    files.sort();
    let mut results = Vec::new();
    for path in files {
        let name = path.to_string_lossy();
        if name.to_lowercase().contains(query) {
            results.push((path, "Matching filename".into()));
        } else if let Ok(file) = fs::File::open(root.join(&path)) {
            let mut bytes = Vec::new();
            if file.take(PREVIEW_LIMIT).read_to_end(&mut bytes).is_ok()
                && !bytes.contains(&0)
                && let Ok(text) = std::str::from_utf8(&bytes)
                && let Some(line) = crate::project_search::excerpt(text, query)
            {
                results.push((path, line));
            }
        }
        if results.len() >= 50 {
            break;
        }
    }
    results
}

fn scan(root: &Path, folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            scan(root, &entry.path(), files)?;
        } else if kind.is_file()
            && let Ok(path) = entry.path().strip_prefix(root)
        {
            files.push(path.into());
        }
    }
    Ok(())
}

fn copy_in(source: &Path, folder: &Path) -> io::Result<PathBuf> {
    let name = source
        .file_name()
        .ok_or_else(|| io::Error::other("The file has no name"))?;
    fs::create_dir_all(folder)?;
    let mut position = 1usize;
    let mut output = folder.join(name);
    loop {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output);
        match file {
            Ok(mut file) => {
                let result =
                    fs::File::open(source).and_then(|mut source| io::copy(&mut source, &mut file));
                if let Err(error) = result {
                    drop(file);
                    let _ = fs::remove_file(&output);
                    return Err(error);
                }
                return Ok(output);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                position += 1;
                let stem = source.file_stem().unwrap_or(name).to_string_lossy();
                let extension = source
                    .extension()
                    .map_or(String::new(), |ext| format!(".{}", ext.to_string_lossy()));
                output = folder.join(format!("{stem} {position}{extension}"));
            }
            Err(error) => return Err(error),
        }
    }
}

fn open_path(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("explorer");
        command.arg("/select,");
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");
    command.arg(path).spawn().map(|_| ())
}

#[derive(Deserialize)]
struct Session {
    #[serde(default)]
    chats: Vec<Conversation>,
}

#[derive(Deserialize)]
struct Conversation {
    #[serde(default)]
    title: String,
    #[serde(default)]
    log: Vec<Exchange>,
}

#[derive(Deserialize)]
struct Exchange {
    #[serde(default)]
    q: String,
    #[serde(default, alias = "answer", alias = "response")]
    a: String,
}

fn transcript(source: &str) -> Option<String> {
    let session = serde_json::from_str::<Session>(source).ok()?;
    let mut output = String::new();
    for conversation in session.chats {
        output.push_str(if conversation.title.is_empty() {
            "Conversation"
        } else {
            &conversation.title
        });
        output.push_str("\n\n");
        for exchange in conversation.log {
            output.push_str(&format!(
                "You\n{}\n\nAssistant\n{}\n\n",
                exchange.q, exchange.a
            ));
        }
    }
    (!output.is_empty()).then_some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_duplicate_file_names_without_overwriting() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let source = from.path().join("result.txt");
        fs::write(&source, "first").unwrap();
        let first = copy_in(&source, to.path()).unwrap();
        fs::write(&source, "second").unwrap();
        let second = copy_in(&source, to.path()).unwrap();
        assert_eq!(fs::read_to_string(first).unwrap(), "first");
        assert_eq!(fs::read_to_string(second).unwrap(), "second");
    }
}
