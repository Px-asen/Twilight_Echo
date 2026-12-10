//! SemVer 2.0 comparison, Twilight Echo compatibility ranges, and topological dependency planning.

use crate::error::{PluginError, Result};
use crate::types::TwilightPluginStatus;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedSemver {
    core: [u64; 3],
    prerelease: Vec<String>,
}

fn parse_semver(value: &str) -> Option<ParsedSemver> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_build = trimmed.split('+').next()?;
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let core_parts: Vec<&str> = core_str.split('.').collect();
    if core_parts.len() != 3 {
        return None;
    }
    let mut core = [0u64; 3];
    for (idx, part) in core_parts.iter().enumerate() {
        if part.is_empty()
            || !part.bytes().all(|b| b.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return None;
        }
        core[idx] = part.parse().ok()?;
    }
    let mut prerelease = Vec::new();
    if let Some(pre) = pre_str {
        if pre.is_empty() {
            return None;
        }
        for ident in pre.split('.') {
            if ident.is_empty()
                || !ident
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return None;
            }
            let is_numeric = ident.bytes().all(|b| b.is_ascii_digit());
            if is_numeric && ident.len() > 1 && ident.starts_with('0') {
                return None;
            }
            prerelease.push(ident.to_string());
        }
    }
    Some(ParsedSemver { core, prerelease })
}

fn cmp_parsed(left: &ParsedSemver, right: &ParsedSemver) -> std::cmp::Ordering {
    for idx in 0..3 {
        match left.core[idx].cmp(&right.core[idx]) {
            std::cmp::Ordering::Equal => {}
            ord => return ord,
        }
    }
    match (left.prerelease.is_empty(), right.prerelease.is_empty()) {
        (true, true) => return std::cmp::Ordering::Equal,
        (true, false) => return std::cmp::Ordering::Greater,
        (false, true) => return std::cmp::Ordering::Less,
        (false, false) => {}
    }
    let len = left.prerelease.len().max(right.prerelease.len());
    for idx in 0..len {
        let Some(a) = left.prerelease.get(idx) else {
            return std::cmp::Ordering::Less;
        };
        let Some(b) = right.prerelease.get(idx) else {
            return std::cmp::Ordering::Greater;
        };
        if a == b {
            continue;
        }
        let num_a = a.bytes().all(|c| c.is_ascii_digit());
        let num_b = b.bytes().all(|c| c.is_ascii_digit());
        return match (num_a, num_b) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
            (false, false) => a.cmp(b),
        };
    }
    std::cmp::Ordering::Equal
}

pub fn is_valid_semver(value: &str) -> bool {
    parse_semver(value).is_some()
}

pub fn compare_semver(left: &str, right: &str) -> Result<std::cmp::Ordering> {
    let a = parse_semver(left)
        .ok_or_else(|| PluginError::InvalidInput(format!("Invalid semantic version: {left}")))?;
    let b = parse_semver(right)
        .ok_or_else(|| PluginError::InvalidInput(format!("Invalid semantic version: {right}")))?;
    Ok(cmp_parsed(&a, &b))
}

pub fn is_supported_semver_range(range: &str) -> bool {
    let trimmed = range.trim();
    if trimmed == "*" {
        return true;
    }
    if parse_semver(trimmed).is_some() {
        return true;
    }
    if let Some(rest) = trimmed
        .strip_prefix(">=")
        .or_else(|| trimmed.strip_prefix('^'))
        .or_else(|| trimmed.strip_prefix('~'))
    {
        return parse_semver(rest.trim()).is_some();
    }
    // Also tolerate full semver crate expressions if valid
    semver::VersionReq::parse(trimmed).is_ok()
}

pub fn is_compatible_twilight_range(range: &str, version: &str) -> bool {
    is_compatible_version_range(range, version, true)
}

pub fn is_compatible_version_range(range: &str, version: &str, include_prerelease: bool) -> bool {
    let Some(actual) = parse_semver(version) else {
        return false;
    };
    let trimmed = range.trim();
    if trimmed == "*" || trimmed.is_empty() {
        return include_prerelease || actual.prerelease.is_empty();
    }
    let (operator, rest) = if let Some(r) = trimmed.strip_prefix(">=") {
        (">=", r)
    } else if let Some(r) = trimmed.strip_prefix('^') {
        ("^", r)
    } else if let Some(r) = trimmed.strip_prefix('~') {
        ("~", r)
    } else {
        ("", trimmed)
    };
    let Some(required) = parse_semver(rest.trim()) else {
        return false;
    };
    if !include_prerelease
        && !actual.prerelease.is_empty()
        && (required.prerelease.is_empty() || actual.core != required.core)
    {
        return false;
    }
    let comparison = cmp_parsed(&actual, &required);
    if operator.is_empty() {
        return comparison == std::cmp::Ordering::Equal;
    }
    if comparison == std::cmp::Ordering::Less {
        return false;
    }
    if operator == ">=" {
        return true;
    }
    let [major, minor, patch] = required.core;
    let upper = if operator == "~" {
        [major, minor + 1, 0]
    } else if major > 0 {
        [major + 1, 0, 0]
    } else if minor > 0 {
        [0, minor + 1, 0]
    } else {
        [0, 0, patch + 1]
    };
    let upper_parsed = ParsedSemver {
        core: upper,
        prerelease: vec!["0".to_string()],
    };
    cmp_parsed(&actual, &upper_parsed) == std::cmp::Ordering::Less
}

#[derive(Debug, Clone)]
pub struct PluginDependencyRecord {
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub status: TwilightPluginStatus,
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct PluginStartupPlan {
    pub ordered_ids: Vec<String>,
    pub failures: BTreeMap<String, String>,
}

/// Computes topological plugin startup order and propagates missing, incompatible, or cyclic dependency failures.
pub fn plan_plugin_startup(descriptors: &[PluginDependencyRecord]) -> PluginStartupPlan {
    let records_by_id: BTreeMap<&str, &PluginDependencyRecord> =
        descriptors.iter().map(|d| (d.id.as_str(), d)).collect();
    let mut enabled: Vec<&PluginDependencyRecord> = descriptors
        .iter()
        .filter(|d| d.enabled && d.status != TwilightPluginStatus::Invalid)
        .collect();
    enabled.sort_by(|a, b| a.id.cmp(&b.id));

    let enabled_by_id: BTreeMap<&str, &PluginDependencyRecord> =
        enabled.iter().map(|d| (d.id.as_str(), *d)).collect();
    let mut failures: BTreeMap<String, String> = BTreeMap::new();

    for descriptor in &enabled {
        if let Some(err) = validate_plugin_dependencies(descriptor, &records_by_id) {
            failures.insert(descriptor.id.clone(), err);
        }
    }
    propagate_dependency_failures(&enabled, &mut failures);

    let mut ordered = Vec::new();
    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut stack: Vec<String> = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn visit(
        id: &str,
        enabled_by_id: &BTreeMap<&str, &PluginDependencyRecord>,
        failures: &mut BTreeMap<String, String>,
        visiting: &mut BTreeSet<String>,
        visited: &mut BTreeSet<String>,
        stack: &mut Vec<String>,
        ordered: &mut Vec<String>,
    ) {
        if failures.contains_key(id) || visited.contains(id) {
            return;
        }
        if visiting.contains(id) {
            let start = stack.iter().position(|s| s == id).unwrap_or(0);
            let mut cycle = stack[start..].to_vec();
            cycle.push(id.to_string());
            let msg = format!("插件依赖存在循环：{}", cycle.join(" -> "));
            for node in cycle {
                failures.insert(node, msg.clone());
            }
            return;
        }
        let Some(desc) = enabled_by_id.get(id) else {
            return;
        };
        visiting.insert(id.to_string());
        stack.push(id.to_string());
        for dep_id in desc.dependencies.keys() {
            if enabled_by_id.contains_key(dep_id.as_str()) {
                visit(
                    dep_id,
                    enabled_by_id,
                    failures,
                    visiting,
                    visited,
                    stack,
                    ordered,
                );
            }
        }
        stack.pop();
        visiting.remove(id);
        visited.insert(id.to_string());
        if !failures.contains_key(id) {
            ordered.push(id.to_string());
        }
    }

    for desc in &enabled {
        visit(
            &desc.id,
            &enabled_by_id,
            &mut failures,
            &mut visiting,
            &mut visited,
            &mut stack,
            &mut ordered,
        );
    }
    propagate_dependency_failures(&enabled, &mut failures);
    ordered.retain(|id| !failures.contains_key(id));

    PluginStartupPlan {
        ordered_ids: ordered,
        failures,
    }
}

pub fn validate_plugin_dependencies(
    descriptor: &PluginDependencyRecord,
    records_by_id: &BTreeMap<&str, &PluginDependencyRecord>,
) -> Option<String> {
    for (dep_id, range) in &descriptor.dependencies {
        let Some(dep) = records_by_id.get(dep_id.as_str()) else {
            return Some(format!("缺少依赖插件 {dep_id}@{range}"));
        };
        if dep.status == TwilightPluginStatus::Invalid {
            return Some(format!("依赖插件 {dep_id} 无效"));
        }
        if !is_compatible_version_range(range, &dep.version, false) {
            return Some(format!(
                "依赖插件 {dep_id} 版本 {} 不满足 {range}",
                dep.version
            ));
        }
        if !dep.enabled {
            return Some(format!("依赖插件 {dep_id} 未启用"));
        }
    }
    None
}

fn propagate_dependency_failures(
    enabled: &[&PluginDependencyRecord],
    failures: &mut BTreeMap<String, String>,
) {
    loop {
        let mut changed = false;
        for desc in enabled {
            if failures.contains_key(&desc.id) {
                continue;
            }
            for dep_id in desc.dependencies.keys() {
                if let Some(dep_err) = failures.get(dep_id).cloned() {
                    failures.insert(
                        desc.id.clone(),
                        format!("依赖插件 {dep_id} 启动条件失败：{dep_err}"),
                    );
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            break;
        }
    }
}
