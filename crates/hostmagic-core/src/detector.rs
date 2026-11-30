use crate::types::{DetectedService, ServiceType};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const CANDIDATE_DIRS: &[&str] = &[
    "frontend",
    "backend",
    "client",
    "server",
    "web",
    "api",
    "app",
    "ui",
    "apps/web",
    "apps/api",
    "apps/client",
    "apps/server",
    "packages/web",
    "packages/api",
    "packages/client",
    "packages/server",
    "services/web",
    "services/api",
];

const FRONTEND_DEPS: &[&str] = &[
    "next",
    "vite",
    "astro",
    "nuxt",
    "remix",
    "@remix-run/node",
    "@remix-run/react",
    "@sveltejs/kit",
    "svelte",
    "vue",
    "@angular/core",
    "solid-js",
    "@builder.io/qwik",
    "react",
    "preact",
    "gatsby",
    "@tanstack/react-router",
    "@tanstack/start",
];

const BACKEND_DEPS: &[&str] = &[
    "@nestjs/core",
    "express",
    "fastify",
    "koa",
    "hono",
    "@adonisjs/core",
    "hapi",
    "@hapi/hapi",
    "polka",
    "strapi",
    "@strapi/strapi",
    "typeorm",
    "prisma",
    "@prisma/client",
    "drizzle-orm",
    "feathers",
    "@feathersjs/feathers",
];

pub fn detect_package_manager(dir: &Path, root_dir: &Path) -> String {
    for d in [dir, root_dir] {
        if d.join("bun.lockb").exists() || d.join("bun.lock").exists() {
            return "bun".to_string();
        }
        if d.join("pnpm-lock.yaml").exists() {
            return "pnpm".to_string();
        }
        if d.join("yarn.lock").exists() {
            return "yarn".to_string();
        }
        if d.join("package-lock.json").exists() {
            return "npm".to_string();
        }
    }
    "npm".to_string()
}

pub fn is_likely_monorepo_root(root_dir: &Path) -> bool {
    let pkg_path = root_dir.join("package.json");
    if let Ok(raw) = fs::read_to_string(pkg_path)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && val.get("workspaces").is_some()
    {
        return true;
    }

    ["pnpm-workspace.yaml", "lerna.json", "turbo.json", "nx.json"]
        .iter()
        .any(|f| root_dir.join(f).exists())
}

fn sanitize_slug(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub fn analyze_directory(
    full_path: &Path,
    relative_path: &str,
    project_name: &str,
    root_dir: &Path,
    tld: &str,
) -> Option<DetectedService> {
    let pkg_path = full_path.join("package.json");
    if !pkg_path.exists() {
        return None;
    }

    let raw = fs::read_to_string(pkg_path).ok()?;
    let pkg = serde_json::from_str::<Value>(&raw).ok()?;

    let mut all_deps = HashSet::new();
    for section in ["dependencies", "devDependencies"] {
        if let Some(obj) = pkg.get(section).and_then(|v| v.as_object()) {
            for k in obj.keys() {
                all_deps.insert(k.as_str());
            }
        }
    }

    let detected_frontend = FRONTEND_DEPS
        .iter()
        .find(|d| all_deps.contains(**d))
        .copied();
    let detected_backend = BACKEND_DEPS
        .iter()
        .find(|d| all_deps.contains(**d))
        .copied();

    let is_root = matches!(relative_path, "." | "" | "./");
    let lower_rel = relative_path.to_ascii_lowercase();

    let (service_type, framework) = if let Some(fw) = detected_frontend {
        (ServiceType::Frontend, Some(fw.to_string()))
    } else if let Some(fw) = detected_backend {
        (ServiceType::Backend, Some(fw.to_string()))
    } else if lower_rel.contains("front")
        || lower_rel.contains("client")
        || lower_rel.contains("web")
        || lower_rel.contains("ui")
    {
        (ServiceType::Frontend, None)
    } else if lower_rel.contains("back")
        || lower_rel.contains("server")
        || lower_rel.contains("api")
    {
        (ServiceType::Backend, None)
    } else {
        (ServiceType::Custom, None)
    };

    let pm = detect_package_manager(full_path, root_dir);
    let scripts = pkg.get("scripts").and_then(|v| v.as_object());

    let script_name = if let Some(sc) = scripts {
        if sc.contains_key("dev") {
            Some("dev".to_string())
        } else if sc.contains_key("start") {
            Some("start".to_string())
        } else {
            sc.keys().next().cloned()
        }
    } else {
        None
    };

    let mut detected_command = if let Some(ref script) = script_name {
        if (pm == "bun" || pm == "pnpm") && script == "dev" {
            format!("{pm} dev")
        } else {
            format!("{pm} run {script}")
        }
    } else {
        format!("{pm} run dev")
    };

    if script_name.is_none() {
        let entry = pkg
            .get("main")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| {
                [
                    "server.js",
                    "index.js",
                    "server.ts",
                    "src/index.ts",
                    "src/index.js",
                ]
                .iter()
                .find(|candidate| full_path.join(candidate).exists())
                .map(|s| (*s).to_string())
            });
        if let Some(entry_file) = entry {
            detected_command = if pm == "bun" {
                format!("bun {entry_file}")
            } else {
                format!("node {entry_file}")
            };
        }
    }

    let suggested_domain = if is_root || service_type == ServiceType::Frontend {
        format!("{project_name}.{tld}")
    } else if service_type == ServiceType::Backend {
        format!("backend.{project_name}.{tld}")
    } else {
        let base = Path::new(relative_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("service");
        let safe = sanitize_slug(base);
        format!("{safe}.{project_name}.{tld}")
    };

    let service_name = if is_root {
        let pkg_name = pkg
            .get("name")
            .and_then(|v| v.as_str())
            .map(|n| {
                let without_scope = if let Some(pos) = n.find('/') {
                    if n.starts_with('@') { &n[pos + 1..] } else { n }
                } else {
                    n
                };
                without_scope
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                            c
                        } else {
                            '-'
                        }
                    })
                    .collect::<String>()
            })
            .unwrap_or_default();
        if !pkg_name.is_empty() {
            pkg_name
        } else if !project_name.is_empty() {
            project_name.to_string()
        } else {
            service_type.as_str().to_string()
        }
    } else {
        Path::new(relative_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(relative_path)
            .to_string()
    };

    Some(DetectedService {
        name: service_name,
        relative_path: if is_root {
            ".".to_string()
        } else {
            relative_path.to_string()
        },
        service_type,
        framework,
        detected_command,
        suggested_domain,
    })
}

pub fn detect_services(root_dir: &Path, project_name: &str, tld: &str) -> Vec<DetectedService> {
    let effective_tld = if tld.trim().is_empty() { "test" } else { tld };
    let mut detected = Vec::new();

    for candidate in CANDIDATE_DIRS {
        let full = root_dir.join(candidate);
        if full.exists()
            && let Some(svc) =
                analyze_directory(&full, candidate, project_name, root_dir, effective_tld)
        {
            detected.push(svc);
        }
    }

    if root_dir.join("package.json").exists() {
        if detected.is_empty() {
            if let Some(root_svc) =
                analyze_directory(root_dir, ".", project_name, root_dir, effective_tld)
            {
                detected.push(root_svc);
            }
        } else if !is_likely_monorepo_root(root_dir)
            && let Some(root_svc) =
                analyze_directory(root_dir, ".", project_name, root_dir, effective_tld)
        {
            let has_fe = detected
                .iter()
                .any(|d| d.service_type == ServiceType::Frontend);
            let has_be = detected
                .iter()
                .any(|d| d.service_type == ServiceType::Backend);
            if root_svc.service_type == ServiceType::Frontend && !has_fe {
                detected.insert(0, root_svc);
            } else if root_svc.service_type == ServiceType::Backend && !has_be {
                detected.push(root_svc);
            }
        }
    }

    detected
}
