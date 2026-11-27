use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::{
    engine::Settings,
    projects::{Library, Project, ProjectModel},
};

#[derive(Deserialize, Default)]
struct Metadata {
    name: Option<String>,
    updated: Option<u64>,
}

#[derive(Deserialize)]
struct SimulationSettings {
    start: f64,
    end: f64,
    points: usize,
}

#[derive(Default)]
pub struct Summary {
    pub imported: usize,
    pub existing: usize,
    pub errors: Vec<String>,
}

impl Summary {
    pub fn explanation(&self) -> String {
        let mut parts = Vec::new();
        if self.imported > 0 {
            parts.push(format!(
                "Imported {} {}",
                self.imported,
                if self.imported == 1 {
                    "project"
                } else {
                    "projects"
                }
            ));
        }
        if self.existing > 0 {
            parts.push(format!("{} already in Nitro", self.existing));
        }
        if !self.errors.is_empty() {
            parts.push(self.errors.join("\n"));
        }
        parts.join(". ")
    }
}

pub fn import(source: &Path, root: PathBuf) -> Result<Summary, String> {
    let source = source.canonicalize().map_err(|error| error.to_string())?;
    let conventional = source.join("workspace");
    let directory = if conventional.is_dir() {
        conventional
            .canonicalize()
            .map_err(|error| error.to_string())?
    } else {
        source
    };
    let mut library = Library::open(root);
    if let Ok(root) = library.root.canonicalize()
        && (root.starts_with(&directory) || directory.starts_with(&root))
    {
        return Err("Choose an SB-modeling-agent folder outside the Nitro project library.".into());
    }
    let projects = discover(&directory).map_err(|error| error.to_string())?;
    if projects.is_empty() {
        return Err(
            "Choose a workspace or project folder containing model.txt or session.json.".into(),
        );
    }
    let mut summary = Summary::default();
    for folder in projects {
        if library
            .entries
            .iter()
            .any(|entry| entry.project.imported_from.as_ref() == Some(&folder))
        {
            summary.existing += 1;
            continue;
        }
        match import_one(&mut library, &folder) {
            Ok(()) => summary.imported += 1,
            Err(error) => summary.errors.push(format!(
                "{}: {error}",
                folder.file_name().unwrap_or_default().to_string_lossy()
            )),
        }
    }
    Ok(summary)
}

fn discover(directory: &Path) -> io::Result<Vec<PathBuf>> {
    if regular_file(&directory.join("session.json")) {
        return Ok(vec![directory.into()]);
    }
    let mut projects = fs::read_dir(directory)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .filter(|path| regular_file(&path.join("session.json")))
        .collect::<Vec<_>>();
    projects.sort();
    if projects.is_empty() && regular_file(&directory.join("model.txt")) {
        projects.push(directory.into());
    }
    Ok(projects)
}

fn import_one(library: &mut Library, origin: &Path) -> io::Result<()> {
    let saved_session = if regular_file(&origin.join("session.json")) {
        fs::read(origin.join("session.json"))?
    } else {
        Vec::new()
    };
    let meta = if saved_session.is_empty() {
        Metadata::default()
    } else {
        serde_json::from_slice(&saved_session)?
    };
    let title = meta
        .name
        .filter(|name| !name.trim().is_empty())
        .or_else(|| {
            origin
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Imported project".into());
    let mut project = Project::new(title);
    if let Some(updated) = meta.updated {
        project.updated = updated;
    }
    project.imported_from = Some(origin.into());
    project.conversations = crate::assistant::import_conversations(&saved_session);
    if !regular_file(&origin.join("model.txt")) {
        project.draft = String::new();
    } else {
        project.draft = fs::read_to_string(origin.join("model.txt"))?;
        project.model = inspect_model(&project.draft);
    }
    if regular_file(&origin.join("settings.json"))
        && let Ok(settings) =
            serde_json::from_slice::<SimulationSettings>(&fs::read(origin.join("settings.json"))?)
        && settings.start.is_finite()
        && settings.end.is_finite()
        && settings.start < settings.end
        && (2..=100_001).contains(&settings.points)
    {
        project.settings = Some(
            (&Settings {
                start: settings.start,
                end: settings.end,
                points: settings.points,
                selections: Vec::new(),
                ..Default::default()
            })
                .into(),
        );
    }
    library.create_with_files(project, |destination, project| {
        copy_tree(origin, destination)?;
        if let Some(model) = &mut project.model {
            model.base = Some(destination.to_path_buf());
        }
        if regular_file(&destination.join("main.py")) {
            project.script_path = Some(destination.join("main.py"));
            if let Ok(source) = fs::read_to_string(destination.join("main.py")) {
                project.script = source;
            }
        }
        Ok(())
    })?;
    Ok(())
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let key = name.to_string_lossy();
        // Private environment data and regenerable dependencies stay in the original workspace.
        if key.starts_with('.') || matches!(key.as_ref(), "node_modules" | "__pycache__") {
            continue;
        }
        let kind = entry.file_type()?;
        let destination = destination.join(&name);
        if kind.is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

fn inspect_model(source: &str) -> Option<ProjectModel> {
    let content = source.trim_start_matches('\u{feff}').trim();
    if content.is_empty() {
        return None;
    }
    let (sbml, format) = if content.starts_with('<') {
        (content.to_owned(), "SBML")
    } else {
        let parsed = antimony::parse(content);
        if parsed.has_errors() {
            return None;
        }
        (antimony::sbml::write_sbml(&parsed.document), "Antimony")
    };
    let document = roxmltree::Document::parse(&sbml).ok()?;
    let node = document
        .root_element()
        .children()
        .find(|node| node.has_tag_name("model"))?;
    let count = |list, element| {
        node.children()
            .find(|node| node.has_tag_name(list))
            .map_or(0, |list| {
                list.children()
                    .filter(|node| node.has_tag_name(element))
                    .count()
            })
    };
    Some(ProjectModel {
        source: source.into(),
        format: format.into(),
        base: None,
        species: count("listOfSpecies", "species"),
        reactions: count("listOfReactions", "reaction"),
        state: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_models_settings_and_artifacts_and_skips_duplicate_origin() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let root = source.path().join("workspace");
        let sample = root.join("sample");
        fs::create_dir_all(sample.join("runs")).unwrap();
        fs::write(
            sample.join("session.json"),
            r#"{"name":"A model","updated":123,"chats":[{"title":"Discussion","log":[]}]}"#,
        )
        .unwrap();
        fs::write(sample.join("model.txt"), crate::engine::DEMO).unwrap();
        fs::write(
            sample.join("settings.json"),
            r#"{"start":0,"end":54,"points":77}"#,
        )
        .unwrap();
        fs::write(sample.join("history.md"), "Earlier work").unwrap();
        fs::write(sample.join("runs/result.csv"), "time,S\n0,10\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("../outside", sample.join("link")).unwrap();
        let first = import(source.path(), destination.path().into()).unwrap();
        assert_eq!(first.imported, 1);
        let again = import(&root, destination.path().into()).unwrap();
        assert_eq!((again.imported, again.existing), (0, 1));
        let library = Library::open(destination.path().into());
        let project = &library.entries[0].project;
        assert_eq!(project.title, "A model");
        assert_eq!(project.settings.as_ref().unwrap().restore().points, 77);
        let model = project.model.as_ref().unwrap();
        assert_eq!((model.species, model.reactions), (4, 3));
        let files = model.base.as_ref().unwrap();
        assert_eq!(
            fs::read_to_string(files.join("history.md")).unwrap(),
            "Earlier work"
        );
        assert!(files.join("runs/result.csv").is_file());
        assert!(fs::symlink_metadata(files.join("link")).is_err());
        assert!(sample.join("model.txt").is_file());
    }
}
