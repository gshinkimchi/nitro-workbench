use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use roadrunner_nitro::rr::{Solver, Value};
use serde::{Deserialize, Serialize};

use crate::engine::Settings;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub title: String,
    #[serde(default)]
    pub imported_from: Option<PathBuf>,
    #[serde(default)]
    pub conversations: Vec<crate::assistant::Conversation>,
    pub updated: u64,
    pub model: Option<ProjectModel>,
    #[serde(default)]
    pub draft: String,
    #[serde(default)]
    pub draft_base: Option<PathBuf>,
    #[serde(default)]
    pub script: String,
    pub script_path: Option<PathBuf>,
    pub settings: Option<SavedSettings>,
}

impl Project {
    pub fn new(title: String) -> Self {
        Self {
            title,
            imported_from: None,
            conversations: Vec::new(),
            updated: now(),
            model: None,
            draft: String::new(),
            draft_base: None,
            script: crate::scripting::EXAMPLE.into(),
            script_path: None,
            settings: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectModel {
    pub source: String,
    pub format: String,
    pub base: Option<PathBuf>,
    pub species: usize,
    pub reactions: usize,
    pub state: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedSettings {
    start: f64,
    end: f64,
    points: usize,
    reset: bool,
    #[serde(default)]
    steady: bool,
    selections: Vec<String>,
    integrator: String,
    parameters: Vec<(String, SavedValue)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum SavedValue {
    Bool(bool),
    Int(i64),
    UInt(u64),
    Double(f64),
    Text(String),
    Doubles(Vec<f64>),
}

impl From<&Settings> for SavedSettings {
    fn from(settings: &Settings) -> Self {
        let parameters = settings
            .solver
            .params
            .iter()
            .filter_map(|parameter| {
                let value = match &parameter.value {
                    Value::Bool(value) => SavedValue::Bool(*value),
                    Value::Int(value) => SavedValue::Int(*value),
                    Value::UInt(value) => SavedValue::UInt(*value),
                    Value::Double(value) if value.is_finite() => SavedValue::Double(*value),
                    Value::Str(value) => SavedValue::Text(value.clone()),
                    Value::Doubles(values) if values.iter().all(|value| value.is_finite()) => {
                        SavedValue::Doubles(values.clone())
                    }
                    _ => return None,
                };
                Some((parameter.name.into(), value))
            })
            .collect();
        Self {
            start: settings.start,
            end: settings.end,
            points: settings.points,
            reset: settings.reset,
            steady: settings.steady,
            selections: settings.selections.clone(),
            integrator: settings.solver.name.into(),
            parameters,
        }
    }
}

impl SavedSettings {
    pub fn restore(&self) -> Settings {
        let mut solver =
            Solver::integrator(&self.integrator).unwrap_or_else(|| Settings::default().solver);
        for (key, value) in &self.parameters {
            let value = match value {
                SavedValue::Bool(value) => Value::Bool(*value),
                SavedValue::Int(value) => Value::Int(*value),
                SavedValue::UInt(value) => Value::UInt(*value),
                SavedValue::Double(value) => Value::Double(*value),
                SavedValue::Text(value) => Value::Str(value.clone()),
                SavedValue::Doubles(values) => Value::Doubles(values.clone()),
            };
            let _ = solver.set(key, value);
        }
        Settings {
            start: self.start,
            end: self.end,
            points: self.points,
            reset: self.reset,
            steady: self.steady,
            selections: self.selections.clone(),
            solver,
        }
    }
}

pub struct Entry {
    pub path: PathBuf,
    pub project: Project,
}

pub struct Library {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub problems: usize,
}

impl Library {
    pub fn open(root: PathBuf) -> Self {
        let mut library = Self {
            root,
            entries: Vec::new(),
            problems: 0,
        };
        match fs::read_dir(&library.root) {
            Ok(dirs) => {
                for item in dirs {
                    let result = item.and_then(|entry| {
                        if !entry.file_type()?.is_dir() {
                            return Ok(None);
                        }
                        let path = entry.path().join("project.json");
                        let project = serde_json::from_slice(&fs::read(&path)?)?;
                        Ok(Some(Entry { path, project }))
                    });
                    match result {
                        Ok(Some(entry)) => library.entries.push(entry),
                        Ok(None) => {}
                        Err(_) => library.problems += 1,
                    }
                }
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => library.problems += 1,
            Err(_) => {}
        }
        library.sort();
        library
    }

    pub fn create(&mut self, project: Project) -> io::Result<PathBuf> {
        self.create_with_files(project, |_, _| Ok(()))
    }

    pub fn create_with_files(
        &mut self,
        mut project: Project,
        initialize: impl FnOnce(&Path, &mut Project) -> io::Result<()>,
    ) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.root)?;
        let directory = tempfile::Builder::new()
            .prefix("project-")
            .tempdir_in(&self.root)?;
        let path = directory.path().join("project.json");
        initialize(&directory.path().join("files"), &mut project)?;
        store(&path, &project)?;
        let _ = directory.keep();
        self.entries.push(Entry {
            path: path.clone(),
            project,
        });
        self.sort();
        Ok(path)
    }

    pub fn save(&mut self, path: &Path, mut project: Project) -> io::Result<()> {
        project.updated = now();
        store(path, &project)?;
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.path == path) {
            entry.project = project;
        }
        self.sort();
        Ok(())
    }

    pub fn get(&self, path: &Path) -> Option<&Project> {
        self.entries
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| &entry.project)
    }

    fn sort(&mut self) {
        self.entries.sort_by(|a, b| {
            b.project
                .updated
                .cmp(&a.project.updated)
                .then_with(|| {
                    a.project
                        .title
                        .to_lowercase()
                        .cmp(&b.project.title.to_lowercase())
                })
                .then_with(|| a.path.cmp(&b.path))
        });
    }
}

fn store(path: &Path, project: &Project) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing project directory"))?;
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(pending.as_file_mut(), project)?;
    pending.flush()?;
    pending.as_file().sync_all()?;
    pending.persist(path)?;
    Ok(())
}

pub fn directory() -> PathBuf {
    if let Some(path) = std::env::var_os("NITRO_PROJECTS_DIR") {
        return path.into();
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::home_dir() {
        return home.join("Library/Application Support/Nitro Workbench/Projects");
    }
    #[cfg(target_os = "windows")]
    if let Some(app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(app_data).join("Nitro Workbench/Projects");
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(data) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))
    {
        return data.join("nitro-workbench/projects");
    }
    PathBuf::from("Nitro Projects")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_list_reopens_independent_documents_with_same_name() {
        let temp = tempfile::tempdir().unwrap();
        let mut library = Library::open(temp.path().into());
        let first = library.create(Project::new("Experiment".into())).unwrap();
        let second = library.create(Project::new("Experiment".into())).unwrap();
        let mut edited = library.get(&first).unwrap().clone();
        edited.draft = "draft source".into();
        edited.script = "print(1)".into();
        let mut settings = Settings::default();
        settings
            .solver
            .set("relative_tolerance", Value::Double(1e-8))
            .unwrap();
        edited.settings = Some((&settings).into());
        library.save(&first, edited).unwrap();
        let library = Library::open(temp.path().into());
        assert_ne!(first, second);
        assert_eq!(library.get(&first).unwrap().draft, "draft source");
        assert_eq!(
            library
                .get(&first)
                .unwrap()
                .settings
                .as_ref()
                .unwrap()
                .restore()
                .solver
                .num("relative_tolerance"),
            1e-8
        );
        assert!(library.get(&second).unwrap().draft.is_empty());
    }
}
