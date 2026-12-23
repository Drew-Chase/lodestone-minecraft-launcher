//! Whether the Minecraft range a jar declares covers a version. Fabric and Quilt write predicates (`>=1.20 <1.21`, `~1.21.1`), and
//! Forge and NeoForge write Maven intervals (`[1.20,1.21)`). A range or a version that cannot be read has no answer, so the
//! caller asks the user rather than guessing.

/// The three numbers of a version. A missing one is zero.
type Version = [u32; 3];

/// The operators a predicate starts with. The two-character ones come first, so `>=` is not read as `>`.
const OPERATORS: [&str; 7] = ["<=", ">=", "<", ">", "=", "~", "^"];

/// The versions between two bounds. Each bound says whether it is included, and a missing one is open.
#[derive(Clone, Copy)]
struct Interval {
    lower: Option<(Version, bool)>,
    upper: Option<(Version, bool)>,
}

impl Interval {
    /// Every version from `lower` up to, and not including, `upper`.
    fn window(lower: Version, upper: Version) -> Self {
        Self {
            lower: Some((lower, true)),
            upper: Some((upper, false)),
        }
    }

    /// Only `version`.
    fn exactly(version: Version) -> Self {
        Self {
            lower: Some((version, true)),
            upper: Some((version, true)),
        }
    }

    fn contains(self, version: Version) -> bool {
        let above = self
            .lower
            .is_none_or(|(bound, included)| version > bound || (included && version == bound));
        let below = self
            .upper
            .is_none_or(|(bound, included)| version < bound || (included && version == bound));
        above && below
    }
}

/// A version as written: its numbers, how many were given, whether it ends in a wildcard, and whether it carries a
/// pre-release suffix (`1.21-`, `1.21-rc.1`).
struct Spec {
    version: Version,
    precision: usize,
    wildcard: bool,
    prerelease: bool,
}

/// Whether `range` covers the Minecraft release `minecraft`. `None` when either cannot be read, which includes every snapshot.
pub(crate) fn covers(range: &str, minecraft: &str) -> Option<bool> {
    let target = spec(minecraft).filter(|spec| !spec.wildcard && !spec.prerelease && spec.precision >= 2)?;
    let range = range.trim();
    if range.starts_with(['[', '(']) {
        maven_covers(range, target.version)
    } else {
        predicate_covers(range, target.version)
    }
}

/// A predicate covers a version when one of its `|` alternatives does. An alternative's terms must all hold.
fn predicate_covers(range: &str, version: Version) -> Option<bool> {
    let mut matched = false;
    for alternative in range.split('|').map(str::trim).filter(|alternative| !alternative.is_empty()) {
        let terms = alternative
            .split(|character: char| character == ',' || character.is_whitespace())
            .filter(|term| !term.is_empty())
            .map(predicate_interval)
            .collect::<Option<Vec<Interval>>>()?;
        matched |= terms.iter().all(|term| term.contains(version));
    }
    (!range.is_empty()).then_some(matched)
}

/// The versions one term of a predicate allows. A term that turns on a pre-release cannot be answered for a release alone, so
/// it is not read, except as the bound of `>=`, `<`, `~` and `^`, where the release is on the same side as its pre-release.
fn predicate_interval(term: &str) -> Option<Interval> {
    if matches!(term, "*" | "x" | "X") {
        return Some(Interval { lower: None, upper: None });
    }
    let (operator, text) = OPERATORS
        .into_iter()
        .find_map(|operator| term.strip_prefix(operator).map(|text| (operator, text)))
        .unwrap_or(("=", term));
    let Spec {
        version,
        precision,
        wildcard,
        prerelease,
    } = spec(text)?;
    if prerelease && !matches!(operator, ">=" | "<" | "~" | "^") {
        return None;
    }
    Some(match operator {
        ">=" => Interval {
            lower: Some((version, true)),
            upper: None,
        },
        ">" => Interval {
            lower: Some((version, false)),
            upper: None,
        },
        "<=" => Interval {
            lower: None,
            upper: Some((version, true)),
        },
        "<" => Interval {
            lower: None,
            upper: Some((version, false)),
        },
        "~" => Interval::window(version, next(version, 1)),
        "^" => Interval::window(version, next(version, 0)),
        _ if wildcard => Interval::window(version, next(version, precision - 1)),
        _ => Interval::exactly(version),
    })
}

/// A Maven range covers a version when one of its intervals does.
fn maven_covers(range: &str, version: Version) -> Option<bool> {
    let mut rest = range;
    let mut matched = false;
    while !rest.is_empty() {
        let included_lower = match rest.chars().next()? {
            '[' => true,
            '(' => false,
            _ => return None,
        };
        let close = rest.find([']', ')'])?;
        let included_upper = rest[close..].starts_with(']');
        matched |= maven_interval(&rest[1..close], included_lower, included_upper)?.contains(version);
        rest = rest[close + 1..].trim_start_matches(|character: char| character == ',' || character.is_whitespace());
    }
    Some(matched)
}

/// The versions between the brackets of one interval: `1.20,1.21`, `1.20,` or a single version.
fn maven_interval(body: &str, included_lower: bool, included_upper: bool) -> Option<Interval> {
    let bound = |text: &str, included: bool| match text.trim() {
        "" => Some(None),
        text => Some(Some((spec(text)?.version, included))),
    };
    match body.split_once(',') {
        None => (included_lower && included_upper).then_some(Interval::exactly(spec(body)?.version)),
        Some((lower, upper)) => Some(Interval {
            lower: bound(lower, included_lower)?,
            upper: bound(upper, included_upper)?,
        }),
    }
}

/// Reads a version of up to three numbers, which may end in a wildcard or carry a pre-release suffix.
fn spec(text: &str) -> Option<Spec> {
    let text = text.trim();
    let (text, prerelease) = match text.split_once('-') {
        Some((release, _)) => (release, true),
        None => (text, false),
    };
    let mut parts: Vec<&str> = text.split('.').collect();
    let wildcard = matches!(parts.last(), Some(&("x" | "X" | "*")));
    if wildcard {
        parts.pop();
    }
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut version = [0; 3];
    for (slot, part) in version.iter_mut().zip(&parts) {
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(Spec {
        version,
        precision: parts.len(),
        wildcard,
        prerelease,
    })
}

/// The first version past every version that shares `version`'s numbers up to `index`.
fn next(version: Version, index: usize) -> Version {
    let mut next = [0; 3];
    next[..=index].copy_from_slice(&version[..=index]);
    next[index] += 1;
    next
}

#[cfg(test)]
#[path = "../../../../tests/app/install/migrate/range.rs"]
mod tests;
