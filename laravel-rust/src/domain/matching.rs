//! Matching. Candidate search reads only consented, plaintext discovery facts and returns opaque
//! handles. Job alerts score listed roles against a seeker's opt-in preferences.

use serde::Serialize;

/// AGSVA clearance levels, lowest to highest. A higher level satisfies a lower requirement.
pub const CLEARANCE_ORDER: [&str; 6] = ["none", "baseline", "nv1", "nv2", "pv", "tspa"];

pub fn clearance_rank(code: Option<&str>) -> usize {
    let code = code.unwrap_or_default().to_lowercase();
    CLEARANCE_ORDER.iter().position(|c| *c == code).unwrap_or(0)
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub handle: String,
    pub clearance_level: Option<String>,
    pub skills: Vec<String>,
    pub location: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CandidateMatch {
    pub handle: String,
    pub score: f64,
    pub matched: Vec<String>,
    pub clearance_level: Option<String>,
    pub location: Option<String>,
    pub skills: Vec<String>,
}

/// Score is the fraction of specified criteria met: clearance meets-or-exceeds, and any skill
/// overlap. Only positive matches return.
pub fn rank_profiles(
    profiles: &[Profile],
    clearance: Option<&str>,
    skills: &[String],
    limit: usize,
) -> Vec<CandidateMatch> {
    let wanted: Vec<String> = skills
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let mut results: Vec<CandidateMatch> = profiles
        .iter()
        .filter_map(|profile| {
            let (mut matched, mut criteria) = (Vec::new(), 0);
            if let Some(level) = clearance.filter(|l| !l.is_empty()) {
                criteria += 1;
                if clearance_rank(profile.clearance_level.as_deref()) >= clearance_rank(Some(level)) {
                    matched.push("clearance".to_owned());
                }
            }
            if !wanted.is_empty() {
                criteria += 1;
                let have: Vec<String> = profile.skills.iter().map(|s| s.to_lowercase()).collect();
                let overlap = wanted.iter().filter(|s| have.contains(s)).count();
                if overlap > 0 {
                    matched.push(format!("skills:{overlap}/{}", wanted.len()));
                }
            }
            if criteria == 0 || matched.is_empty() {
                return None;
            }

            Some(CandidateMatch {
                handle: profile.handle.clone(),
                score: ((matched.len() as f64 / criteria as f64) * 100.0).round() / 100.0,
                matched,
                clearance_level: profile.clearance_level.clone(),
                location: profile.location.clone(),
                skills: profile.skills.clone(),
            })
        })
        .collect();

    results.sort_by(|a, b| b.score.total_cmp(&a.score));
    results.truncate(limit);
    results
}

pub struct Role<'a> {
    pub skills: &'a [String],
    pub location: Option<&'a str>,
    pub employment_type: Option<&'a str>,
    pub work_arrangement: Option<&'a str>,
    pub salary_min: Option<i32>,
    pub salary_max: Option<i32>,
}

pub struct Preferences<'a> {
    pub skills: &'a [String],
    pub locations: &'a [String],
    pub employment_types: &'a [String],
    pub work_arrangements: &'a [String],
    pub minimum_salary: Option<i32>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct JobMatch {
    pub matches: bool,
    pub score: i32,
    pub matched_skills: Vec<String>,
    pub reason: &'static str,
}

fn normalise(value: &str) -> String {
    value
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn skill_matches(role: &str, preferred: &str) -> bool {
    let (role, preferred) = (normalise(role), normalise(preferred));
    role == preferred || role.contains(&preferred) || preferred.contains(&role)
}

fn dedup(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = Vec::new();
    for value in values.filter(|v| !v.is_empty()) {
        if !seen.contains(&value) {
            seen.push(value);
        }
    }
    seen
}

pub fn evaluate(role: &Role<'_>, prefs: &Preferences<'_>, minimum_score: i32) -> JobMatch {
    let role_skills = dedup(role.skills.iter().map(|s| normalise(s)));
    let preferred = dedup(prefs.skills.iter().map(|s| normalise(s)));
    let fail = |score, matched_skills, reason| JobMatch {
        matches: false,
        score,
        matched_skills,
        reason,
    };

    if role_skills.is_empty() || preferred.is_empty() {
        return fail(0, Vec::new(), "skills_missing");
    }

    let matched_skills: Vec<String> = role
        .skills
        .iter()
        .filter(|r| preferred.iter().any(|p| skill_matches(r, p)))
        .cloned()
        .collect();
    let distinct = dedup(matched_skills.iter().map(|s| normalise(s))).len();
    let score = ((distinct as f64 / role_skills.len() as f64) * 100.0).round() as i32;

    if score < minimum_score {
        return fail(score, matched_skills, "skill_score");
    }
    if !prefs.locations.is_empty()
        && !role.location.is_some_and(|location| {
            prefs
                .locations
                .iter()
                .any(|p| normalise(location).contains(&normalise(p)))
        })
    {
        return fail(score, matched_skills, "location");
    }
    if !prefs.employment_types.is_empty()
        && !role
            .employment_type
            .is_some_and(|t| prefs.employment_types.iter().any(|p| p == t))
    {
        return fail(score, matched_skills, "employment_type");
    }
    if !prefs.work_arrangements.is_empty()
        && !role
            .work_arrangement
            .is_some_and(|w| prefs.work_arrangements.iter().any(|p| p == w))
    {
        return fail(score, matched_skills, "work_arrangement");
    }
    let ceiling = role.salary_max.or(role.salary_min);
    if let Some(minimum) = prefs.minimum_salary
        && !ceiling.is_some_and(|c| c >= minimum)
    {
        return fail(score, matched_skills, "salary");
    }

    JobMatch {
        matches: true,
        score,
        matched_skills,
        reason: "matched",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn clearance_meets_or_exceeds() {
        let profiles = vec![
            Profile {
                handle: "a".into(),
                clearance_level: Some("nv2".into()),
                skills: strings(&["Rust"]),
                location: None,
            },
            Profile {
                handle: "b".into(),
                clearance_level: Some("baseline".into()),
                skills: vec![],
                location: None,
            },
        ];
        let ranked = rank_profiles(&profiles, Some("nv1"), &strings(&["rust", "go"]), 20);

        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].handle, "a");
        assert_eq!(ranked[0].score, 1.0);
        assert_eq!(ranked[0].matched, strings(&["clearance", "skills:1/2"]));
    }

    #[test]
    fn job_alerts_apply_every_preference() {
        let role_skills = strings(&["Rust", "Postgres", "Kubernetes", "AWS"]);
        let role = Role {
            skills: &role_skills,
            location: Some("Canberra ACT"),
            employment_type: Some("permanent"),
            work_arrangement: Some("hybrid"),
            salary_min: Some(150_000),
            salary_max: None,
        };
        let skills = strings(&["rust", "postgres"]);
        let locations = strings(&["canberra"]);
        let empty: Vec<String> = vec![];
        let prefs = Preferences {
            skills: &skills,
            locations: &locations,
            employment_types: &empty,
            work_arrangements: &empty,
            minimum_salary: Some(140_000),
        };

        let result = evaluate(&role, &prefs, 50);
        assert!(result.matches);
        assert_eq!(result.score, 50);

        assert_eq!(evaluate(&role, &prefs, 60).reason, "skill_score");
        let rich = Preferences {
            minimum_salary: Some(200_000),
            ..prefs
        };
        assert_eq!(evaluate(&role, &rich, 50).reason, "salary");
    }
}
