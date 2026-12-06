//! Asking Modgrade about the Mods tab's mods. Each mod is asked about by its file's SHA-1, which Modgrade answers for that
//! exact download, and by the Modrinth or CurseForge project its record names, which Modgrade answers for the project.
//! A file's own answer wins. Answers are kept in the database for [`FRESH_FOR`], so the tab shows them at once and only
//! new or stale values reach Modgrade. Nothing is sent while the Privacy switch is off.

use std::collections::HashMap;
use std::sync::LazyLock;

use iced::Task;
use lodestone_modgrade::{Answer, Client, Query, Security};
use tracing::warn;

use super::database::Database;
use super::mod_actions::Message;
use super::pages::instance::Tab;
use super::pages::instance::mods::{FileCheck, Grade};
use super::shared_library::ModSource;
use super::{LodestoneAppMessage, LodestoneLauncher};

/// How long an answer is trusted. Modgrade refreshes its data every two hours.
const FRESH_FOR: i64 = 2 * 60 * 60;

/// The one client, which spaces its own requests to stay inside Modgrade's limit. It names the launcher and its site, as
/// Modgrade asks, and nothing about the player.
static MODGRADE: LazyLock<Client> =
    LazyLock::new(|| Client::new(format!("Lodestone/{} (+https://lodestonelauncher.com)", LodestoneLauncher::VERSION)));

/// What one mod is asked about: its file's hash, and its project when a record names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    pub file_name: String,
    pub file: Option<Query>,
    pub project: Option<Query>,
}

impl Subject {
    /// The values to ask about for the jar `file_name`, from its record and the hash kept for it.
    pub fn of(file_name: String, record: Option<&ModSource>, hash: Option<&str>) -> Self {
        let sha1 = record.and_then(|record| record.sha1.as_deref()).or(hash);
        let project = record.and_then(|record| match record.platform.as_str() {
            "modrinth" => Query::modrinth(&record.project_id),
            "curseforge" => record.project_id.parse().ok().map(Query::CurseForge),
            _ => None,
        });
        Self {
            file_name,
            file: sha1.and_then(Query::sha1),
            project,
        }
    }

    /// The grade the answers give this mod: the file's answer when Modgrade knows the file, else the project's. A file
    /// answer that names another project than the mod's record is set aside: some files (a blank one, a common library)
    /// were uploaded to many projects, and the record knows which one this mod is.
    pub fn grade(&self, answers: &HashMap<String, Answer>) -> Option<Grade> {
        let file = self
            .file
            .as_ref()
            .and_then(|query| answers.get(&query.key()))
            .filter(|answer| answer.found && self.same_project(answer));
        let project = self
            .project
            .as_ref()
            .and_then(|query| answers.get(&query.key()))
            .filter(|answer| answer.found);
        let (answer, for_file) = match (file, project) {
            (Some(file), _) => (file, true),
            (None, Some(project)) => (project, false),
            (None, None) => return None,
        };
        let file_check = match file.and_then(|answer| answer.file.as_ref()) {
            Some(result) if result.result != Security::NotChecked => FileCheck::Checked(lodestone_modgrade::file_page(&result.sha1)),
            Some(_) => FileCheck::NotChecked,
            None => FileCheck::NotScanned,
        };
        Some(Grade {
            security: answer.security()?.clone(),
            project: answer.project.clone().or_else(|| project.and_then(|project| project.project.clone())),
            for_file,
            confirmed: answer.confirmed_malware(),
            file: file_check,
        })
    }
}

impl Subject {
    /// Whether a file answer is about the project the mod's record names. With no record, any answer is.
    fn same_project(&self, answer: &Answer) -> bool {
        let named = answer.project.as_ref();
        match &self.project {
            None => true,
            Some(Query::Modrinth(id)) => named.and_then(|project| project.modrinth_id.as_deref()) == Some(id.as_str()),
            Some(Query::CurseForge(id)) => named.and_then(|project| project.curseforge_id) == Some(*id),
            Some(Query::Sha1(_)) => true,
        }
    }
}

impl LodestoneLauncher {
    /// Asks Modgrade about the shown instance's mods, when the Mods tab is open and the Privacy switch allows it. With the
    /// switch off, the badges go.
    pub(super) fn modgrade_due(&mut self) -> Task<LodestoneAppMessage> {
        if !self.settings_values.privacy.modgrade_checks {
            self.instance_page.mods_mut().set_grades(HashMap::new());
            return Task::none();
        }
        let (Some(instance), Some(db)) = (self.instance_page.instance().map(|instance| instance.id.clone()), self.db.clone()) else {
            return Task::none();
        };
        let shown = self.instance_page.mods();
        if self.instance_page.tab() != Tab::Content || !shown.has_mods() || !self.modgrading.insert(instance.clone()) {
            return Task::none();
        }
        let subjects = shown.grade_subjects();
        let generation = self.instance_page.generation();
        let asked = instance.clone();
        Task::perform(grade_mods(db, instance, subjects), move |result| {
            LodestoneAppMessage::ModActions(Message::Graded {
                generation,
                instance: asked.clone(),
                result,
            })
        })
    }

    /// Modgrade's answers arrived. They show while the page still shows the instance they are for.
    pub(super) fn modgrade_answered(&mut self, generation: u64, instance: &str, result: Result<HashMap<String, Grade>, String>) {
        self.modgrading.remove(instance);
        match result {
            Ok(grades) if generation == self.instance_page.generation() && self.settings_values.privacy.modgrade_checks => {
                self.instance_page.mods_mut().set_grades(grades);
            }
            Ok(_) => {}
            Err(error) => warn!("Asking Modgrade about the mods of {instance} failed: {error}"),
        }
    }
}

/// The grade of each mod that Modgrade knows, by file name. Kept answers younger than [`FRESH_FOR`] are used as they are,
/// and the rest are asked for. When Modgrade cannot be reached, older kept answers stand in.
async fn grade_mods(db: Database, instance: String, mods: Vec<(String, Option<ModSource>)>) -> Result<HashMap<String, Grade>, String> {
    let hashes: HashMap<String, String> = db
        .jar_hashes(&instance)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|hash| (hash.file_name, hash.sha1))
        .collect();
    let subjects: Vec<Subject> = mods
        .into_iter()
        .map(|(file_name, record)| {
            let hash = hashes.get(&file_name).map(String::as_str);
            Subject::of(file_name, record.as_ref(), hash)
        })
        .collect();
    let queries: Vec<Query> = subjects
        .iter()
        .flat_map(|subject| subject.file.iter().chain(subject.project.iter()).cloned())
        .collect();
    if queries.is_empty() {
        return Ok(HashMap::new());
    }
    let keys: Vec<String> = queries.iter().map(Query::key).collect();
    let now = chrono::Utc::now().timestamp();
    let mut answers = db.modgrade_answers(&keys, now - FRESH_FOR).await?;
    let missing: Vec<Query> = queries.into_iter().filter(|query| !answers.contains_key(&query.key())).collect();
    if !missing.is_empty() {
        match MODGRADE.lookup(&missing).await {
            Ok(fetched) => {
                let fetched: Vec<Answer> = fetched.into_values().collect();
                if let Err(error) = db.save_modgrade_answers(&fetched, now).await {
                    warn!("Could not keep Modgrade's answers: {error}");
                }
                answers.extend(fetched.into_iter().map(|answer| (answer.query.clone(), answer)));
            }
            Err(error) => {
                warn!("Modgrade could not be asked, so older answers stand in: {error}");
                let older = db.modgrade_answers(&keys, 0).await?;
                for (key, answer) in older {
                    answers.entry(key).or_insert(answer);
                }
            }
        }
    }
    Ok(subjects
        .iter()
        .filter_map(|subject| Some((subject.file_name.clone(), subject.grade(&answers)?)))
        .collect())
}

#[cfg(test)]
#[path = "../../tests/app/modgrade.rs"]
mod tests;
