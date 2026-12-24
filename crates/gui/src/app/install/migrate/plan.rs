//! What a migration does with each mod: the group a mod falls into for the target version, the choice made about it, and the changes
//! those choices add up to. Everything here is pure, so the scan's network answers and the user's choices are its only inputs.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use lodestone_loaders::ModDependencyKind;
use lodestone_platforms::{ContentFile, ContentVersion};

use super::range::covers;
use crate::app::install::mods::{primary, required};
use crate::app::pages::discover::Source;
use crate::app::pages::instance::files::mods::ModFile;
use crate::app::shared_library::ModSource;

/// Why a mod needs the user to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// No platform knows the jar, and it does not say which versions it runs on.
    Unlinked,
    /// No platform knows the jar, and the range it declares leaves the target out.
    Excluded,
    /// Its platform could not be asked.
    LookupFailed,
    /// It comes from CurseForge, and this build has no key to ask with.
    NoKey,
    /// A release exists, but a mod it requires, named here, has none.
    MissingDependency(String),
}

/// How a mod stands against the target version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Group {
    /// A release exists for the target.
    Ready,
    /// No release is listed for the target, but a jar says it runs on it: the build it moves onto, or the installed one when it has none.
    Declares,
    /// Its platform has no release for the target.
    Blocked,
    /// The launcher cannot tell, so the user decides.
    Undecided(Reason),
}

/// A release a mod can move onto, with the jar it ships.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub source: Source,
    pub project_id: String,
    /// The project's name, which its record keeps.
    pub name: String,
    pub version: ContentVersion,
    pub file: ContentFile,
}

impl Release {
    /// The version as the wizard shows it. CurseForge gives a release no number, so its file name stands in, without the extension.
    pub fn version_label(&self) -> &str {
        let number = self.version.version_number.as_str();
        number.strip_suffix(".jar").unwrap_or(number)
    }
}

/// One jar of the instance, as the scan found it.
#[derive(Debug, Clone)]
pub struct Found {
    pub file: ModFile,
    /// The platform record the instance holds of it.
    pub record: Option<ModSource>,
    /// The projects the jar is known to be, by its record and by its hash.
    pub projects: Vec<(Source, String)>,
    pub group: Group,
    /// The release that replaces the jar. `None` where there is none, or where the jar already is that release.
    pub update: Option<Release>,
}

impl Found {
    /// Whether the user has to look at the mod: it is on, and it has no release for the target.
    pub fn is_problem(&self) -> bool {
        self.file.enabled && matches!(self.group, Group::Blocked | Group::Undecided(_))
    }
}

/// What to do with a mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Choice {
    /// Moves the mod onto its release, or keeps the jar as it is when it has none.
    Take,
    /// Switches the mod off.
    Disable,
}

/// The result of a scan: the instance's jars, and the releases of the projects they newly require.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    pub mods: Vec<Found>,
    pub dependencies: Vec<Release>,
}

/// One jar a migration writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub release: Release,
    /// The jar it replaces. `None` for a new dependency.
    pub replaces: Option<String>,
    /// Whether the jar is written switched off, as the one it replaces was.
    pub disabled: bool,
}

impl Install {
    /// The name the jar takes in `mods/`.
    pub fn file_name(&self) -> String {
        if self.disabled {
            format!("{}.disabled", self.release.file.name)
        } else {
            self.release.file.name.clone()
        }
    }
}

/// Everything a migration changes in `mods/`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub install: Vec<Install>,
    /// The jars switched off, by file name.
    pub disable: Vec<String>,
}

/// What the platforms answered about the instance's jars.
#[derive(Debug, Clone, Default)]
pub struct Answers {
    /// The release each hash is on Modrinth, and the newest release of its project for the target. `None` when Modrinth could not be asked.
    pub modrinth: Option<ModrinthAnswers>,
    pub curseforge: CurseForgeAnswers,
}

#[derive(Debug, Clone, Default)]
pub struct ModrinthAnswers {
    pub known: HashMap<String, ContentVersion>,
    pub latest: HashMap<String, ContentVersion>,
}

/// CurseForge's answer about the projects asked for.
#[derive(Debug, Clone, Default)]
pub enum CurseForgeAnswers {
    /// This build has no key.
    NoKey,
    #[default]
    Failed,
    /// The newest release of each project for the target. A project CurseForge answered for with no release is held as `None`.
    Answered(HashMap<String, Option<ContentVersion>>),
}

/// Sorts one jar into its group, with the release it moves onto. The recorded platform's release wins over the other's.
pub fn classify(file: ModFile, record: Option<ModSource>, sha1: Option<&str>, answers: &Answers, minecraft: &str) -> Found {
    let source = record.as_ref().and_then(|record| Source::from_key(&record.platform));
    let on_curseforge = record.as_ref().filter(|_| source == Some(Source::CurseForge));
    let name = record.as_ref().map_or_else(|| file.name.clone(), |record| record.name.clone());
    let known = sha1.zip(answers.modrinth.as_ref()).and_then(|(sha1, modrinth)| modrinth.known.get(sha1));

    let mut projects = Vec::new();
    if let (Some(source), Some(record)) = (source, &record) {
        projects.push((source, record.project_id.clone()));
    }
    if let Some(project) = known.and_then(|version| version.project_id.clone())
        && !projects.contains(&(Source::Modrinth, project.clone()))
    {
        projects.push((Source::Modrinth, project));
    }

    let modrinth = sha1
        .zip(answers.modrinth.as_ref())
        .and_then(|(sha1, modrinth)| modrinth.latest.get(sha1))
        .and_then(|version| release_of(Source::Modrinth, version.project_id.clone()?, name.clone(), version.clone()));
    let curseforge = on_curseforge.and_then(|record| match &answers.curseforge {
        CurseForgeAnswers::Answered(found) => {
            let version = found.get(&record.project_id)?.clone()?;
            release_of(Source::CurseForge, record.project_id.clone(), name.clone(), version)
        }
        CurseForgeAnswers::NoKey | CurseForgeAnswers::Failed => None,
    });
    let release = curseforge.or(modrinth);

    if let Some(release) = release {
        let same_jar = release.file.sha1.as_deref().zip(sha1).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        let same_release = source == Some(release.source) && record.as_ref().is_some_and(|record| record.version_id == release.version.id);
        return Found {
            file,
            record,
            projects,
            group: Group::Ready,
            update: (!same_jar && !same_release).then_some(release),
        };
    }

    let range = file
        .dependencies
        .iter()
        .find(|dependency| dependency.id == "minecraft")
        .and_then(|dependency| dependency.version_range.as_deref());
    let covered = range.and_then(|range| covers(range, minecraft));
    let group = if covered == Some(true) {
        Group::Declares
    } else if let Some(record) = on_curseforge {
        match &answers.curseforge {
            CurseForgeAnswers::NoKey => Group::Undecided(Reason::NoKey),
            CurseForgeAnswers::Answered(found) if found.contains_key(&record.project_id) => Group::Blocked,
            _ => Group::Undecided(Reason::LookupFailed),
        }
    } else if answers.modrinth.is_none() || sha1.is_none() {
        Group::Undecided(Reason::LookupFailed)
    } else if known.is_some() || source == Some(Source::Modrinth) {
        Group::Blocked
    } else if covered == Some(false) {
        Group::Undecided(Reason::Excluded)
    } else {
        Group::Undecided(Reason::Unlinked)
    };
    Found {
        file,
        record,
        projects,
        group,
        update: None,
    }
}

/// `version` as a release to install, when it ships a jar that can be downloaded and written into `mods/`.
pub fn release_of(source: Source, project_id: String, name: String, version: ContentVersion) -> Option<Release> {
    let file = primary(&version)?;
    let plain = lodestone_platforms::paths::is_contained(&file.name) && !file.name.contains('/') && file.name.ends_with(".jar");
    (plain && !file.url.is_empty()).then_some(Release {
        source,
        project_id,
        name,
        version,
        file,
    })
}

impl Scan {
    /// The choice each mod starts with. A mod that needs a decision has none.
    pub fn defaults(&self) -> BTreeMap<String, Choice> {
        self.mods
            .iter()
            .filter_map(|found| {
                let choice = match found.group {
                    _ if !found.file.enabled => Choice::Take,
                    Group::Ready | Group::Declares => Choice::Take,
                    Group::Blocked => Choice::Disable,
                    Group::Undecided(_) => return None,
                };
                Some((found.file.file_name.clone(), choice))
            })
            .collect()
    }

    /// The mods with no choice yet.
    pub fn undecided(&self, choices: &BTreeMap<String, Choice>) -> usize {
        self.mods.iter().filter(|found| !choices.contains_key(&found.file.file_name)).count()
    }

    /// The changes the choices add up to. `None` while a mod has no choice.
    pub fn changes(&self, choices: &BTreeMap<String, Choice>) -> Option<Changes> {
        let mut changes = Changes::default();
        // Two jars of one project move onto one jar, so the second only makes way for it.
        let mut written: BTreeSet<String> = BTreeSet::new();
        let mut queue: VecDeque<(Source, String)> = VecDeque::new();
        for found in &self.mods {
            let name = &found.file.file_name;
            match choices.get(name)? {
                Choice::Disable if found.file.enabled => changes.disable.push(name.clone()),
                Choice::Disable => {}
                Choice::Take => {
                    let Some(release) = &found.update else { continue };
                    let install = Install {
                        release: release.clone(),
                        replaces: Some(name.clone()),
                        disabled: !found.file.enabled,
                    };
                    if found.file.enabled {
                        queue.extend(requirements(release));
                    }
                    written.insert(release.file.name.clone());
                    changes.install.push(install);
                }
            }
        }
        let mut seen: BTreeSet<(&str, String)> = BTreeSet::new();
        while let Some((source, project)) = queue.pop_front() {
            if !seen.insert((source.key(), project.clone())) {
                continue;
            }
            let Some(release) = self
                .dependencies
                .iter()
                .find(|release| release.source == source && release.project_id == project)
            else {
                continue;
            };
            queue.extend(requirements(release));
            if written.insert(release.file.name.clone()) {
                changes.install.push(Install {
                    release: release.clone(),
                    replaces: None,
                    disabled: false,
                });
            }
        }
        Some(changes)
    }

    /// The mods that stay on but require one the choices switch off: each switched-off mod's name, with the names of those that need it.
    pub fn broken(&self, choices: &BTreeMap<String, Choice>) -> Vec<(String, Vec<String>)> {
        let on = |found: &&Found| found.file.enabled && choices.get(&found.file.file_name) != Some(&Choice::Disable);
        let kept: Vec<&Found> = self.mods.iter().filter(on).collect();
        self.mods
            .iter()
            .filter(|found| found.file.enabled && choices.get(&found.file.file_name) == Some(&Choice::Disable))
            // Another copy that stays on still answers the mods that need it.
            .filter(|found| !kept.iter().any(|other| other.file.id.is_some() && other.file.id == found.file.id))
            .filter_map(|found| {
                let needs: Vec<String> = kept
                    .iter()
                    .filter(|other| other.requires(found))
                    .map(|other| other.file.name.clone())
                    .collect();
                (!needs.is_empty()).then(|| (found.file.name.clone(), needs))
            })
            .collect()
    }

    /// The choices of an unattended update that switches off whatever is not ready, and then every mod that requires one of those.
    /// `None` when a platform could not be asked, since that says nothing about the mod.
    pub fn disable_unready(&self) -> Option<BTreeMap<String, Choice>> {
        if self.has_failed_lookup() {
            return None;
        }
        let mut choices = self.defaults();
        for found in &self.mods {
            choices.entry(found.file.file_name.clone()).or_insert(Choice::Disable);
        }
        loop {
            let off: Vec<&Found> = self
                .mods
                .iter()
                .filter(|found| choices.get(&found.file.file_name) == Some(&Choice::Disable))
                .collect();
            let broken: Vec<String> = self
                .mods
                .iter()
                .filter(|found| found.file.enabled && choices.get(&found.file.file_name) != Some(&Choice::Disable))
                .filter(|found| off.iter().any(|gone| found.requires(gone) && !self.has_other_copy(gone, &choices)))
                .map(|found| found.file.file_name.clone())
                .collect();
            if broken.is_empty() {
                return Some(choices);
            }
            choices.extend(broken.into_iter().map(|name| (name, Choice::Disable)));
        }
    }

    /// Whether every mod that is on has a release for the target, or says it runs on it.
    pub fn all_ready(&self) -> bool {
        !self.mods.iter().any(Found::is_problem)
    }

    /// Whether a mod that is on could not be looked up.
    pub fn has_failed_lookup(&self) -> bool {
        self.mods
            .iter()
            .any(|found| found.file.enabled && matches!(found.group, Group::Undecided(Reason::LookupFailed | Reason::NoKey)))
    }

    fn has_other_copy(&self, gone: &Found, choices: &BTreeMap<String, Choice>) -> bool {
        self.mods.iter().any(|other| {
            other.file.enabled
                && other.file.id.is_some()
                && other.file.id == gone.file.id
                && choices.get(&other.file.file_name) != Some(&Choice::Disable)
        })
    }
}

impl Found {
    /// Whether the mod needs `other`, by what its jar declares or by what the release it moves onto names.
    pub(super) fn requires(&self, other: &Found) -> bool {
        let declared = other.file.id.as_deref().is_some_and(|id| {
            self.file
                .dependencies
                .iter()
                .any(|dependency| dependency.kind == ModDependencyKind::Required && dependency.id == id)
        });
        let named = self
            .update
            .as_ref()
            .is_some_and(|release| requirements(release).iter().any(|project| other.projects.contains(project)));
        declared || named
    }
}

/// The projects a release requires, on its own platform.
pub fn requirements(release: &Release) -> Vec<(Source, String)> {
    required(&release.version)
        .into_iter()
        .filter_map(|dependency| Some((release.source, dependency.project_id?)))
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/app/install/migrate/plan.rs"]
mod tests;
