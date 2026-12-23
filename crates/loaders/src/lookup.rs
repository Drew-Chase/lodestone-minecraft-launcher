//! Finding the build a modpack or another launcher names among the builds a loader lists. The same build is written many
//! ways: with the loader's name in front (`forge-47.2.0`), with the Minecraft version around it (`1.20.1-forge-47.2.0`),
//! with a Maven classifier behind it (`1.21.1-52.1.0:universal`), or not by number at all (`latest`, `recommended`).

use std::cmp::Ordering;

use crate::meta::LoaderVersion;

/// A build a pack asks for without numbering it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Named {
    /// The newest build for the Minecraft version.
    Latest,
    /// The build the loader recommends for the Minecraft version, or the newest when it recommends none.
    Recommended,
}

impl Named {
    /// The word `wanted` is, when it is one of the two a pack may write in place of a number.
    pub(crate) fn of(wanted: &str) -> Option<Self> {
        match wanted.trim().to_ascii_lowercase().as_str() {
            "latest" => Some(Named::Latest),
            "recommended" => Some(Named::Recommended),
            _ => None,
        }
    }
}

/// The build `wanted` names, without what is written around it: surrounding space, a Maven classifier, and the loader's own
/// name, alone or after the Minecraft version. `1.20.1-forge-47.2.0` becomes `1.20.1-47.2.0`, and `neoforge-21.1.77` becomes
/// `21.1.77`. A name with none of these comes back as it is.
pub(crate) fn normalise<'a>(loader: &str, minecraft: &str, wanted: &'a str) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;

    let wanted = wanted.trim();
    // A Maven coordinate's version ends where its classifier starts.
    let wanted = wanted.split_once(':').map_or(wanted, |(version, _)| version);
    if let Some(build) = strip_prefix_ignoring_case(wanted, loader).and_then(|rest| rest.strip_prefix('-')) {
        return Cow::Borrowed(build);
    }
    let after_minecraft = wanted.strip_prefix(minecraft).and_then(|rest| rest.strip_prefix('-'));
    if let Some(build) = after_minecraft
        .and_then(|rest| strip_prefix_ignoring_case(rest, loader))
        .and_then(|rest| rest.strip_prefix('-'))
        && !minecraft.is_empty()
    {
        return Cow::Owned(format!("{minecraft}-{build}"));
    }
    Cow::Borrowed(wanted)
}

/// `text` without `prefix` at its start, whatever the case of either. `None` when it does not start with it.
fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &text[prefix.len()..])
}

/// A build's version without the tag that marks it as not a release: `26.4.0.16-beta` is `26.4.0.16`, and
/// `26.1.0.0-alpha.1+snapshot-1` is `26.1.0.0`.
pub(crate) fn untagged(version: &str) -> &str {
    version.split(['-', '+']).next().unwrap_or(version)
}

/// The newest of `builds`: the stable one with the highest number, or the highest of all when none is stable. The order the
/// loader lists them in is not relied on, since each source lists its own way.
pub(crate) fn newest(builds: &[LoaderVersion]) -> Option<&LoaderVersion> {
    let highest = |stable_only: bool| {
        builds
            .iter()
            .filter(|build| build.stable || !stable_only)
            .max_by(|a, b| compare(&a.version, &b.version))
    };
    highest(true).or_else(|| highest(false))
}

/// Orders two versions by their numbers, read left to right: `47.10.0` is above `47.9.3`. Everything between the numbers is
/// a separator, so `1.20.1-47.2.0` and `47.2.0` compare by the numbers each holds.
pub(crate) fn compare(a: &str, b: &str) -> Ordering {
    let numbers = |version: &str| -> Vec<u64> {
        version
            .split(|character: char| !character.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().unwrap_or(u64::MAX))
            .collect()
    };
    numbers(a).cmp(&numbers(b))
}

#[cfg(test)]
#[path = "../tests/lookup.rs"]
mod tests;
