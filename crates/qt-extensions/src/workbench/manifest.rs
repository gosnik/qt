//! Strict `plugin.toml` v1 parsing and package dependency resolution.
//!
//! This module deliberately has no dependency on the legacy `extension.json`
//! manifest: workbench packages are an independently verified input boundary.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail, ensure};
use semver::{Version, VersionReq};
use serde::Deserialize;

/// The only package-manifest format accepted by this module.
pub const MANIFEST_VERSION: u32 = 1;

/// A decoded, validated `plugin.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub manifest_version: u32,
    pub plugin: Plugin,
    pub dependencies: BTreeMap<String, VersionReq>,
    pub permissions: Permissions,
    pub providers: Vec<Provider>,
    pub capabilities: Vec<Capability>,
    pub exports: Exports,
    pub assets: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: Version,
    pub publisher: Option<String>,
    pub sdk: Option<VersionReq>,
    pub entry: Option<String>,
    pub activation: Option<String>,
    pub state_schema: Option<u32>,
    pub generated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Permissions {
    pub request: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub id: String,
    pub interface: String,
    pub order: Vec<String>,
    pub wasm: Option<String>,
    pub native: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capability {
    pub id: String,
    pub provider: String,
    pub mode: String,
    pub input_schema: String,
    pub output_schema: String,
    pub required_permissions: Vec<String>,
    pub ai_exposable: bool,
    pub idempotency: String,
}

/// Explicit namespaced registrations owned by this package.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Exports {
    pub views: Vec<String>,
    pub commands: Vec<String>,
    pub layouts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    manifest_version: u32,
    plugin: RawPlugin,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
    #[serde(default)]
    permissions: RawPermissions,
    #[serde(default)]
    providers: Vec<RawProvider>,
    #[serde(default)]
    capabilities: Vec<RawCapability>,
    #[serde(default)]
    exports: RawExports,
    #[serde(default)]
    assets: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPlugin {
    id: String,
    name: String,
    version: String,
    publisher: Option<String>,
    sdk: Option<String>,
    entry: Option<String>,
    activation: Option<String>,
    state_schema: Option<u32>,
    #[serde(default)]
    generated: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawPermissions {
    #[serde(default)]
    request: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProvider {
    id: String,
    interface: String,
    #[serde(default)]
    order: Vec<String>,
    wasm: Option<String>,
    #[serde(default)]
    native: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCapability {
    id: String,
    provider: String,
    mode: String,
    input_schema: String,
    output_schema: String,
    #[serde(default)]
    required_permissions: Vec<String>,
    #[serde(default)]
    ai_exposable: bool,
    idempotency: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawExports {
    #[serde(default)]
    views: Vec<String>,
    #[serde(default)]
    commands: Vec<String>,
    #[serde(default)]
    layouts: Vec<String>,
}

impl Manifest {
    /// Parses TOML and rejects invalid, ambiguous, or unsafe declarations.
    pub fn parse(source: &str) -> Result<Self> {
        ensure!(source.len() <= 128 * 1024, "manifest exceeds 128 KiB");
        let raw: RawManifest = toml::from_str(source).context("invalid plugin.toml")?;
        ensure!(
            raw.manifest_version == MANIFEST_VERSION,
            "unsupported manifest_version {}; expected {MANIFEST_VERSION}",
            raw.manifest_version
        );
        validate_id("plugin.id", &raw.plugin.id, true)?;
        ensure!(
            !raw.plugin.id.contains('@') && !raw.plugin.id.starts_with("core."),
            "reserved plugin identifier"
        );
        ensure!(
            raw.plugin
                .activation
                .as_deref()
                .is_none_or(|v| v == "project"),
            "unsupported activation mode"
        );
        ensure!(
            raw.plugin.state_schema.is_none_or(|v| v > 0),
            "invalid state schema"
        );
        ensure!(
            raw.dependencies.len() <= 64
                && raw.providers.len() <= 16
                && raw.capabilities.len() <= 128,
            "too many manifest declarations"
        );
        ensure!(
            !raw.plugin.name.trim().is_empty(),
            "plugin.name must not be empty"
        );
        let version = Version::parse(&raw.plugin.version).context("invalid plugin.version")?;
        let sdk = raw
            .plugin
            .sdk
            .as_deref()
            .map(VersionReq::parse)
            .transpose()
            .context("invalid plugin.sdk")?;
        ensure!(
            sdk.is_some() || raw.plugin.entry.is_none() && raw.providers.is_empty(),
            "plugin.sdk is required when declaring an entry or provider"
        );
        if let Some(entry) = &raw.plugin.entry {
            validate_path("plugin.entry", entry)?;
        }

        ensure!(raw.assets.len() <= 16, "too many text assets");
        let mut paths = BTreeSet::new();
        for (name, path) in &raw.assets {
            validate_id("asset name", name, false)?;
            validate_path("asset path", path)?;
            ensure!(
                path.starts_with("assets/") && paths.insert(path),
                "assets must use distinct paths under assets/"
            );
        }

        let mut dependencies = BTreeMap::new();
        for (id, requirement) in raw.dependencies {
            validate_id("dependencies key", &id, true)?;
            ensure!(id != raw.plugin.id, "plugin must not depend on itself");
            let requirement = VersionReq::parse(&requirement)
                .with_context(|| format!("invalid dependency requirement for {id}"))?;
            dependencies.insert(id, requirement);
        }

        let permissions = Permissions {
            request: raw.permissions.request,
        };
        validate_unique_nonempty("permissions.request", &permissions.request)?;

        let mut provider_ids = BTreeSet::new();
        let mut providers = Vec::with_capacity(raw.providers.len());
        for raw in raw.providers {
            validate_id("providers.id", &raw.id, false)?;
            ensure!(
                provider_ids.insert(raw.id.clone()),
                "duplicate provider id `{}`",
                raw.id
            );
            validate_interface("providers.interface", &raw.interface)?;
            ensure!(
                raw.wasm.is_some() || !raw.native.is_empty(),
                "provider `{}` has no implementation",
                raw.id
            );
            if let Some(path) = &raw.wasm {
                validate_path("providers.wasm", path)?;
            }
            for (target, path) in &raw.native {
                ensure!(is_target(target), "invalid native target `{target}`");
                validate_path("providers.native", path)?;
            }
            for backend in &raw.order {
                ensure!(
                    matches!(backend.as_str(), "wasm" | "native"),
                    "invalid provider backend `{backend}`"
                );
            }
            validate_unique_nonempty("providers.order", &raw.order)?;
            providers.push(Provider {
                id: raw.id,
                interface: raw.interface,
                order: raw.order,
                wasm: raw.wasm,
                native: raw.native,
            });
        }

        let mut capability_ids = BTreeSet::new();
        let mut capabilities = Vec::with_capacity(raw.capabilities.len());
        for raw in raw.capabilities {
            validate_interface("capabilities.id", &raw.id)?;
            ensure!(
                providers.iter().any(|provider| provider.id == raw.provider
                    && provider
                        .interface
                        .split_once('@')
                        .is_some_and(|(interface, _)| raw
                            .id
                            .starts_with(&format!("{interface}.")))),
                "capability must belong to its provider interface"
            );
            ensure!(
                capability_ids.insert(raw.id.clone()),
                "duplicate capability id `{}`",
                raw.id
            );
            ensure!(
                provider_ids.contains(&raw.provider),
                "capability `{}` references unknown provider `{}`",
                raw.id,
                raw.provider
            );
            ensure!(
                matches!(raw.mode.as_str(), "query" | "command" | "job" | "stream"),
                "invalid capability mode `{}`",
                raw.mode
            );
            ensure!(
                matches!(
                    raw.idempotency.as_str(),
                    "pure" | "idempotent" | "side_effecting"
                ),
                "invalid capability idempotency `{}`",
                raw.idempotency
            );
            validate_path("capabilities.input_schema", &raw.input_schema)?;
            validate_path("capabilities.output_schema", &raw.output_schema)?;
            validate_unique_nonempty(
                "capabilities.required_permissions",
                &raw.required_permissions,
            )?;
            for permission in &raw.required_permissions {
                ensure!(
                    permissions.request.contains(permission),
                    "capability `{}` requires undeclared permission `{permission}`",
                    raw.id
                );
            }
            capabilities.push(Capability {
                id: raw.id,
                provider: raw.provider,
                mode: raw.mode,
                input_schema: raw.input_schema,
                output_schema: raw.output_schema,
                required_permissions: raw.required_permissions,
                ai_exposable: raw.ai_exposable,
                idempotency: raw.idempotency,
            });
        }

        let exports = Exports {
            views: raw.exports.views,
            commands: raw.exports.commands,
            layouts: raw.exports.layouts,
        };
        validate_exports(&exports, &raw.plugin.id)?;
        Ok(Self {
            manifest_version: raw.manifest_version,
            plugin: Plugin {
                id: raw.plugin.id,
                name: raw.plugin.name,
                version,
                publisher: raw.plugin.publisher,
                sdk,
                entry: raw.plugin.entry,
                activation: raw.plugin.activation,
                state_schema: raw.plugin.state_schema,
                generated: raw.plugin.generated,
            },
            dependencies,
            permissions,
            providers,
            capabilities,
            exports,
            assets: raw.assets,
        })
    }

    /// All package-relative files mentioned by the manifest, sorted and deduplicated.
    pub fn referenced_files(&self) -> Vec<String> {
        let mut paths = BTreeSet::new();
        paths.extend(self.assets.values().cloned());
        paths.extend(self.plugin.entry.iter().cloned());
        for provider in &self.providers {
            paths.extend(provider.wasm.iter().cloned());
            paths.extend(provider.native.values().cloned());
        }
        for capability in &self.capabilities {
            paths.insert(capability.input_schema.clone());
            paths.insert(capability.output_schema.clone());
        }
        paths.into_iter().collect()
    }
}

fn validate_exports(exports: &Exports, owner: &str) -> Result<()> {
    let mut all = BTreeSet::new();
    for (kind, paths) in [
        ("exports.views", &exports.views),
        ("exports.commands", &exports.commands),
        ("exports.layouts", &exports.layouts),
    ] {
        validate_unique_nonempty(kind, paths)?;
        for id in paths {
            validate_id(kind, id, true)?;
            ensure!(
                id.starts_with(&format!("{owner}.")),
                "{kind} id `{id}` is not owned by `{owner}`"
            );
            ensure!(
                all.insert(id),
                "export id `{id}` is duplicated across export types"
            );
        }
    }
    Ok(())
}

fn validate_unique_nonempty(field: &str, values: &[String]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for value in values {
        ensure!(
            !value.trim().is_empty(),
            "{field} must not contain an empty value"
        );
        ensure!(seen.insert(value), "{field} contains duplicate `{value}`");
    }
    Ok(())
}

fn validate_interface(field: &str, value: &str) -> Result<()> {
    let (name, major) = value.split_once('@').context("missing interface version")?;
    validate_id(field, name, true)?;
    ensure!(
        major
            .parse::<u16>()
            .is_ok_and(|n| n > 0 && n.to_string() == major),
        "invalid interface major version"
    );
    Ok(())
}

fn validate_id(field: &str, value: &str, namespaced: bool) -> Result<()> {
    ensure!(
        !value.is_empty() && value.len() <= 160 && !value.contains("..") && value.is_ascii(),
        "{field} must be non-empty ASCII"
    );
    ensure!(
        value.bytes().all(|b| b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || matches!(b, b'.' | b'_' | b'-')),
        "{field} contains an invalid character"
    );
    let punctuated_edge = matches!(value.as_bytes().first(), Some(b'.' | b'-' | b'_'))
        || matches!(value.as_bytes().last(), Some(b'.' | b'-' | b'_'));
    ensure!(
        !punctuated_edge,
        "{field} must not start or end with punctuation"
    );
    if namespaced {
        ensure!(value.contains('.'), "{field} must be namespaced");
    }
    Ok(())
}

fn validate_path(field: &str, path: &str) -> Result<()> {
    ensure!(
        !path.is_empty() && path.is_ascii(),
        "{field} must be a non-empty ASCII path"
    );
    ensure!(
        !path.starts_with('/')
            && !path.starts_with('\\')
            && !path.contains('\\')
            && !path.contains('\0'),
        "{field} must be a relative canonical path"
    );
    ensure!(
        path.split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".."),
        "{field} must not contain empty, `.` or `..` components"
    );
    Ok(())
}

fn is_target(target: &str) -> bool {
    !target.is_empty()
        && target
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// One verified package available to the dependency solver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageCandidate {
    pub manifest: Manifest,
    /// Content digest emitted into the resolved lock; it is not trusted until
    /// archive verification has independently established it.
    pub digest: String,
}

/// An exact package selected for a lock file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResolvedPackage {
    pub id: String,
    pub version: Version,
    pub digest: String,
}

/// A deterministic dependency lock, sorted by package id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resolution {
    pub packages: Vec<ResolvedPackage>,
}

/// Resolves all dependencies of `roots`, selecting the greatest compatible
/// version, then the lexicographically smallest digest as a stable tie-break.
pub fn solve_dependencies(
    roots: &[Manifest],
    available: &[PackageCandidate],
) -> Result<Resolution> {
    let mut candidates: BTreeMap<String, Vec<&PackageCandidate>> = BTreeMap::new();
    for candidate in available {
        ensure!(
            !candidate.digest.is_empty(),
            "package `{}` {} has no digest",
            candidate.manifest.plugin.id,
            candidate.manifest.plugin.version
        );
        candidates
            .entry(candidate.manifest.plugin.id.clone())
            .or_default()
            .push(candidate);
    }
    for versions in candidates.values_mut() {
        versions.sort_by(|left, right| {
            right
                .manifest
                .plugin
                .version
                .cmp(&left.manifest.plugin.version)
                .then_with(|| left.digest.cmp(&right.digest))
        });
    }

    let mut requirements: BTreeMap<String, Vec<VersionReq>> = BTreeMap::new();
    for root in roots {
        for (id, requirement) in &root.dependencies {
            requirements
                .entry(id.clone())
                .or_default()
                .push(requirement.clone());
        }
    }
    let mut selected = BTreeMap::new();
    let mut budget = 10_000;
    search(&candidates, &mut requirements, &mut selected, &mut budget)?;
    Ok(Resolution {
        packages: selected
            .into_iter()
            .map(|(id, candidate)| ResolvedPackage {
                id,
                version: candidate.manifest.plugin.version.clone(),
                digest: candidate.digest.clone(),
            })
            .collect(),
    })
}

fn search<'a>(
    candidates: &BTreeMap<String, Vec<&'a PackageCandidate>>,
    requirements: &mut BTreeMap<String, Vec<VersionReq>>,
    selected: &mut BTreeMap<String, &'a PackageCandidate>,
    budget: &mut usize,
) -> Result<()> {
    ensure!(
        selected.len() <= 128 && *budget > 0,
        "dependency search budget exceeded"
    );
    *budget -= 1;
    for (id, candidate) in selected.iter() {
        ensure!(
            requirements[id]
                .iter()
                .all(|r| r.matches(&candidate.manifest.plugin.version)),
            "incompatible transitive requirement for {id}"
        );
    }
    let Some(id) = requirements
        .keys()
        .find(|id| !selected.contains_key(*id))
        .cloned()
    else {
        return ensure_acyclic(selected);
    };
    let constraints = requirements[&id].clone();
    let choices = candidates
        .get(&id)
        .ok_or_else(|| anyhow::anyhow!("missing dependency `{id}`"))?;
    let mut last_error = None;
    for candidate in choices.iter().copied().filter(|candidate| {
        constraints
            .iter()
            .all(|requirement| requirement.matches(&candidate.manifest.plugin.version))
    }) {
        let saved_requirements = requirements.clone();
        selected.insert(id.clone(), candidate);
        for (dependency, requirement) in &candidate.manifest.dependencies {
            requirements
                .entry(dependency.clone())
                .or_default()
                .push(requirement.clone());
        }
        match search(candidates, requirements, selected, budget) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
        *requirements = saved_requirements;
        selected.remove(&id);
    }
    match last_error {
        Some(error) => bail!("cannot resolve `{id}`: {error}"),
        None => bail!("no compatible version for dependency `{id}`"),
    }
}

fn ensure_acyclic(selected: &BTreeMap<String, &PackageCandidate>) -> Result<()> {
    fn visit<'a>(
        id: &'a str,
        selected: &'a BTreeMap<String, &PackageCandidate>,
        visiting: &mut Vec<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> Result<()> {
        if let Some(position) = visiting.iter().position(|current| *current == id) {
            let mut cycle = visiting[position..].to_vec();
            cycle.push(id);
            bail!("dependency cycle: {}", cycle.join(" -> "));
        }
        if !done.insert(id) {
            return Ok(());
        }
        visiting.push(id);
        let package = selected.get(id).expect("selected dependency must exist");
        for dependency in package.manifest.dependencies.keys() {
            visit(dependency, selected, visiting, done)?;
        }
        visiting.pop();
        Ok(())
    }
    let mut done = BTreeSet::new();
    for id in selected.keys() {
        visit(id, selected, &mut Vec::new(), &mut done)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str, version: &str, dependencies: &str) -> Manifest {
        Manifest::parse(&format!("manifest_version = 1\n[plugin]\nid = \"{id}\"\nname = \"Test\"\nversion = \"{version}\"\n{dependencies}")) .unwrap()
    }

    #[test]
    fn parses_strict_manifest_and_collects_references() {
        let manifest = Manifest::parse(
            r#"
manifest_version = 1
[plugin]
id = "example.robotics.workbench"
name = "Robotics"
version = "1.0.0"
sdk = ">=1, <2"
entry = "init.rhai"
[permissions]
request = ["artifact.read"]
[exports]
views = ["example.robotics.workbench.robot"]
commands = ["example.robotics.workbench.run"]
layouts = ["example.robotics.workbench.main"]
[[providers]]
id = "kinematics"
interface = "example.robotics.kinematics@1"
wasm = "providers/robotics.wasm"
[[capabilities]]
id = "example.robotics.kinematics.solve@1"
provider = "kinematics"
mode = "job"
input_schema = "schemas/in.json"
output_schema = "schemas/out.json"
required_permissions = ["artifact.read"]
ai_exposable = false
idempotency = "pure"
"#,
        )
        .unwrap();
        assert_eq!(
            manifest.referenced_files(),
            [
                "init.rhai",
                "providers/robotics.wasm",
                "schemas/in.json",
                "schemas/out.json"
            ]
        );
        assert!(Manifest::parse("manifest_version = 1\nunknown = true").is_err());
    }

    #[test]
    fn solver_prefers_highest_version_and_stable_digest() {
        let root = manifest(
            "example.root",
            "1.0.0",
            "[dependencies]\n'example.dep' = \">=1, <3\"\n",
        );
        let candidates = [
            PackageCandidate {
                manifest: manifest("example.dep", "1.0.0", ""),
                digest: "z".into(),
            },
            PackageCandidate {
                manifest: manifest("example.dep", "2.0.0", ""),
                digest: "b".into(),
            },
            PackageCandidate {
                manifest: manifest("example.dep", "2.0.0", ""),
                digest: "a".into(),
            },
        ];
        let lock = solve_dependencies(&[root], &candidates).unwrap();
        assert_eq!(lock.packages[0].version, Version::parse("2.0.0").unwrap());
        assert_eq!(lock.packages[0].digest, "a");
    }

    #[test]
    fn late_constraint_backtracks_to_already_selected_dependency() {
        let root = manifest(
            "example.root",
            "1.0.0",
            "[dependencies]\n'example.a' = '*'\n'example.b' = '*'",
        );
        let candidates = [
            ("example.a", "2.0.0", ""),
            ("example.a", "1.0.0", ""),
            ("example.b", "1.0.0", "[dependencies]\n'example.a' = '^1'"),
        ]
        .map(|(id, v, deps)| PackageCandidate {
            manifest: manifest(id, v, deps),
            digest: format!("{id}-{v}"),
        });
        let lock = solve_dependencies(&[root], &candidates).unwrap();
        assert_eq!(lock.packages[0].version.major, 1);
    }

    #[test]
    fn solver_reports_missing_and_cycles() {
        let root = manifest(
            "example.root",
            "1.0.0",
            "[dependencies]\n'example.a' = \"*\"\n",
        );
        assert!(
            solve_dependencies(std::slice::from_ref(&root), &[])
                .unwrap_err()
                .to_string()
                .contains("missing dependency")
        );
        let a = PackageCandidate {
            manifest: manifest(
                "example.a",
                "1.0.0",
                "[dependencies]\n'example.b' = \"*\"\n",
            ),
            digest: "a".into(),
        };
        let b = PackageCandidate {
            manifest: manifest(
                "example.b",
                "1.0.0",
                "[dependencies]\n'example.a' = \"*\"\n",
            ),
            digest: "b".into(),
        };
        assert!(
            solve_dependencies(&[root], &[a, b])
                .unwrap_err()
                .to_string()
                .contains("cycle")
        );
    }
}
