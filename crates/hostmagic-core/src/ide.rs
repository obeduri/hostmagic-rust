use serde::Serialize;
#[cfg(target_os = "windows")]
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IdeCategory {
    Primary,
    Ai,
    Jetbrains,
    Editor,
    Terminal,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeDefinition {
    pub id: &'static str,
    pub name: &'static str,
    pub button_label: &'static str,
    pub category: IdeCategory,
    pub commands: &'static [&'static str],
    pub is_terminal_cli: bool,
    pub cli_command: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchResult {
    pub success: bool,
    pub message: String,
    pub ide: String,
    pub command_used: Option<String>,
    pub url_scheme_used: bool,
}

pub static SUPPORTED_IDES: &[IdeDefinition] = &[
    IdeDefinition {
        id: "antigravity",
        name: "Antigravity",
        button_label: "Open in Antigravity",
        category: IdeCategory::Primary,
        commands: &["antigravity", "agy", "antigravity-ide"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "claude",
        name: "Claude Code",
        button_label: "Open in Claude Code",
        category: IdeCategory::Ai,
        commands: &["claude"],
        is_terminal_cli: true,
        cli_command: Some("claude"),
    },
    IdeDefinition {
        id: "codex",
        name: "Codex",
        button_label: "Open in Codex",
        category: IdeCategory::Ai,
        commands: &["codex"],
        is_terminal_cli: true,
        cli_command: Some("codex"),
    },
    IdeDefinition {
        id: "vscode",
        name: "VS Code",
        button_label: "Open in VS Code",
        category: IdeCategory::Primary,
        commands: &["code", "code-insiders"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "cursor",
        name: "Cursor",
        button_label: "Open in Cursor",
        category: IdeCategory::Ai,
        commands: &["cursor"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "windsurf",
        name: "Windsurf",
        button_label: "Open in Windsurf",
        category: IdeCategory::Ai,
        commands: &["windsurf"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "zed",
        name: "Zed",
        button_label: "Open in Zed",
        category: IdeCategory::Editor,
        commands: &["zed", "zedit"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "sublime",
        name: "Sublime Text",
        button_label: "Open in Sublime Text",
        category: IdeCategory::Editor,
        commands: &["subl", "sublime_text"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "notepadplusplus",
        name: "Notepad++",
        button_label: "Open in Notepad++",
        category: IdeCategory::Editor,
        commands: &["notepad++", "notepad-plus-plus"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "visualstudio",
        name: "Visual Studio",
        button_label: "Open in Visual Studio",
        category: IdeCategory::Editor,
        commands: &["devenv"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "webstorm",
        name: "WebStorm",
        button_label: "Open in WebStorm",
        category: IdeCategory::Jetbrains,
        commands: &["webstorm", "webstorm64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "datagrip",
        name: "DataGrip",
        button_label: "Open in DataGrip",
        category: IdeCategory::Jetbrains,
        commands: &["datagrip", "datagrip64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "pycharm",
        name: "PyCharm",
        button_label: "Open in PyCharm",
        category: IdeCategory::Jetbrains,
        commands: &["pycharm", "pycharm64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "intellij",
        name: "IntelliJ IDEA",
        button_label: "Open in IntelliJ IDEA",
        category: IdeCategory::Jetbrains,
        commands: &["idea", "idea64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "androidstudio",
        name: "Android Studio",
        button_label: "Open in Android Studio",
        category: IdeCategory::Jetbrains,
        commands: &["studio", "studio64.exe", "android-studio"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "phpstorm",
        name: "PhpStorm",
        button_label: "Open in PhpStorm",
        category: IdeCategory::Jetbrains,
        commands: &["phpstorm", "phpstorm64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "goland",
        name: "GoLand",
        button_label: "Open in GoLand",
        category: IdeCategory::Jetbrains,
        commands: &["goland", "goland64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "clion",
        name: "CLion",
        button_label: "Open in CLion",
        category: IdeCategory::Jetbrains,
        commands: &["clion", "clion64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "rider",
        name: "Rider",
        button_label: "Open in Rider",
        category: IdeCategory::Jetbrains,
        commands: &["rider", "rider64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "rubymine",
        name: "RubyMine",
        button_label: "Open in RubyMine",
        category: IdeCategory::Jetbrains,
        commands: &["rubymine", "rubymine64.exe"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "fleet",
        name: "Fleet",
        button_label: "Open in Fleet",
        category: IdeCategory::Jetbrains,
        commands: &["fleet"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "void",
        name: "Void",
        button_label: "Open in Void",
        category: IdeCategory::Ai,
        commands: &["void"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "positron",
        name: "Positron",
        button_label: "Open in Positron",
        category: IdeCategory::Editor,
        commands: &["positron"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "trae",
        name: "Trae",
        button_label: "Open in Trae",
        category: IdeCategory::Ai,
        commands: &["trae"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "neovim",
        name: "Neovim",
        button_label: "Open in Neovim",
        category: IdeCategory::Editor,
        commands: &["nvim"],
        is_terminal_cli: true,
        cli_command: Some("nvim ."),
    },
    IdeDefinition {
        id: "helix",
        name: "Helix",
        button_label: "Open in Helix",
        category: IdeCategory::Editor,
        commands: &["hx"],
        is_terminal_cli: true,
        cli_command: Some("hx ."),
    },
    IdeDefinition {
        id: "emacs",
        name: "Emacs",
        button_label: "Open in Emacs",
        category: IdeCategory::Editor,
        commands: &["emacs", "runemacs"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "eclipse",
        name: "Eclipse",
        button_label: "Open in Eclipse",
        category: IdeCategory::Editor,
        commands: &["eclipse"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "xcode",
        name: "Xcode",
        button_label: "Open in Xcode",
        category: IdeCategory::Editor,
        commands: &["xed"],
        is_terminal_cli: false,
        cli_command: None,
    },
    IdeDefinition {
        id: "terminal",
        name: "Terminal",
        button_label: "Open in Terminal",
        category: IdeCategory::Terminal,
        commands: &["wt", "pwsh", "powershell", "cmd"],
        is_terminal_cli: true,
        cli_command: Some(""),
    },
    IdeDefinition {
        id: "explorer",
        name: "File Explorer",
        button_label: "Open in File Explorer",
        category: IdeCategory::Terminal,
        commands: &["explorer"],
        is_terminal_cli: false,
        cli_command: None,
    },
];

pub fn supported_ides() -> &'static [IdeDefinition] {
    SUPPORTED_IDES
}

pub fn find_ide(id_or_name: &str) -> Option<&'static IdeDefinition> {
    let clean: String = id_or_name
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    SUPPORTED_IDES.iter().find(|i| {
        let name_clean: String = i
            .name
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        i.id == clean || name_clean == clean
    })
}

pub fn build_url_scheme(ide_id: &str, folder_path: &Path) -> Option<String> {
    let norm = folder_path.to_string_lossy().replace('\\', "/");
    let encoded = norm.replace(' ', "%20");
    match ide_id {
        "antigravity" => Some(format!("antigravity://file/{encoded}")),
        "vscode" => Some(format!("vscode://file/{encoded}")),
        "cursor" => Some(format!("cursor://file/{encoded}")),
        "windsurf" => Some(format!("windsurf://file/{encoded}")),
        "zed" => Some(format!("zed://file/{encoded}")),
        "webstorm" => Some(format!("webstorm://open?url=file://{encoded}")),
        "datagrip" => Some(format!("datagrip://open?url=file://{encoded}")),
        "pycharm" => Some(format!("pycharm://open?url=file://{encoded}")),
        "intellij" => Some(format!("idea://open?url=file://{encoded}")),
        "phpstorm" => Some(format!("phpstorm://open?url=file://{encoded}")),
        "goland" => Some(format!("goland://open?url=file://{encoded}")),
        "clion" => Some(format!("clion://open?url=file://{encoded}")),
        "rider" => Some(format!("rider://open?url=file://{encoded}")),
        "rubymine" => Some(format!("rubymine://open?url=file://{encoded}")),
        _ => None,
    }
}

fn find_executable_in_path(command: &str) -> Option<PathBuf> {
    let inherited = std::env::var_os("PATH").map(|s| s.to_string_lossy().into_owned());
    let path_str = crate::process::build_runtime_path(inherited.as_deref(), &[]);
    if path_str.is_empty() {
        return None;
    }
    let path_var = std::ffi::OsString::from(path_str);
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.PS1".to_string())
            .split(';')
            .map(str::to_string)
            .chain(std::iter::once(String::new()))
            .collect()
    } else {
        vec![String::new()]
    };

    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let file_name = if !ext.is_empty()
                && !command
                    .to_ascii_lowercase()
                    .ends_with(&ext.to_ascii_lowercase())
            {
                format!("{command}{ext}")
            } else {
                command.to_string()
            };
            let candidate = dir.join(file_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn windows_known_paths(ide_id: &str) -> Vec<PathBuf> {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let pf = std::env::var("PROGRAMFILES").unwrap_or_default();
    let pf86 = std::env::var("PROGRAMFILES(X86)").unwrap_or_default();
    let l = Path::new(&local);
    let p = Path::new(&pf);
    let p86 = Path::new(&pf86);
    match ide_id {
        "antigravity" => vec![
            l.join("Programs/antigravity/Antigravity.exe"),
            l.join("Programs/Antigravity IDE/Antigravity IDE.exe"),
            l.join("agy/bin/agy.exe"),
        ],
        "vscode" => vec![
            l.join("Programs/Microsoft VS Code/Code.exe"),
            l.join("Programs/Microsoft VS Code Insiders/Code - Insiders.exe"),
            p.join("Microsoft VS Code/Code.exe"),
        ],
        "cursor" => vec![l.join("Programs/cursor/Cursor.exe")],
        "windsurf" => vec![l.join("Programs/Windsurf/Windsurf.exe")],
        "zed" => vec![l.join("Programs/Zed/Zed.exe"), l.join("Zed/Zed.exe")],
        "sublime" => vec![
            p.join("Sublime Text/sublime_text.exe"),
            p.join("Sublime Text 3/sublime_text.exe"),
            p86.join("Sublime Text/sublime_text.exe"),
        ],
        "notepadplusplus" => vec![
            p.join("Notepad++/notepad++.exe"),
            p86.join("Notepad++/notepad++.exe"),
        ],
        "visualstudio" => vec![
            p.join("Microsoft Visual Studio/2022/Community/Common7/IDE/devenv.exe"),
            p.join("Microsoft Visual Studio/2022/Professional/Common7/IDE/devenv.exe"),
            p.join("Microsoft Visual Studio/2022/Enterprise/Common7/IDE/devenv.exe"),
            p86.join("Microsoft Visual Studio/2019/Community/Common7/IDE/devenv.exe"),
            p86.join("Microsoft Visual Studio/2019/Professional/Common7/IDE/devenv.exe"),
        ],
        "webstorm" => vec![l.join("Programs/WebStorm/bin/webstorm64.exe")],
        "datagrip" => vec![l.join("Programs/DataGrip/bin/datagrip64.exe")],
        "pycharm" => vec![
            l.join("Programs/PyCharm/bin/pycharm64.exe"),
            l.join("Programs/PyCharm Community/bin/pycharm64.exe"),
        ],
        "intellij" => vec![
            l.join("Programs/IntelliJ IDEA Ultimate/bin/idea64.exe"),
            l.join("Programs/IntelliJ IDEA Community/bin/idea64.exe"),
        ],
        "androidstudio" => vec![
            p.join("Android/Android Studio/bin/studio64.exe"),
            l.join("Programs/Android Studio/bin/studio64.exe"),
        ],
        "phpstorm" => vec![l.join("Programs/PhpStorm/bin/phpstorm64.exe")],
        "goland" => vec![l.join("Programs/GoLand/bin/goland64.exe")],
        "clion" => vec![l.join("Programs/CLion/bin/clion64.exe")],
        "rider" => vec![l.join("Programs/Rider/bin/rider64.exe")],
        "rubymine" => vec![l.join("Programs/RubyMine/bin/rubymine64.exe")],
        "fleet" => vec![l.join("Programs/Fleet/Fleet.exe")],
        "void" => vec![p.join("Void/Void.exe"), l.join("Programs/Void/Void.exe")],
        "positron" => vec![l.join("Programs/Positron/Positron.exe")],
        "trae" => vec![l.join("Programs/Trae/Trae.exe")],
        _ => Vec::new(),
    }
}

#[cfg(target_os = "windows")]
fn find_jetbrains_toolbox_binary(ide_id: &str) -> Option<PathBuf> {
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let apps_dir = Path::new(&local).join("JetBrains/Toolbox/apps");
    if !apps_dir.exists() {
        return None;
    }
    let id_lower = ide_id.to_ascii_lowercase();
    for product in fs::read_dir(apps_dir).ok()?.flatten() {
        let name = product.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.contains(&id_lower) {
            continue;
        }
        for channel in fs::read_dir(product.path()).ok()?.flatten() {
            for ver in fs::read_dir(channel.path()).ok()?.flatten() {
                let bin_dir = ver.path().join("bin");
                if bin_dir.exists()
                    && let Ok(files) = fs::read_dir(&bin_dir)
                {
                    for f in files.flatten() {
                        let fname = f.file_name().to_string_lossy().to_string();
                        if fname.ends_with("64.exe") || fname.ends_with(".exe") {
                            return Some(f.path());
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn mac_app_names(ide_id: &str) -> &'static [&'static str] {
    match ide_id {
        "antigravity" => &["Antigravity.app", "Antigravity IDE.app"],
        "vscode" => &[
            "Visual Studio Code.app",
            "Visual Studio Code - Insiders.app",
        ],
        "cursor" => &["Cursor.app"],
        "windsurf" => &["Windsurf.app"],
        "zed" => &["Zed.app"],
        "sublime" => &["Sublime Text.app"],
        "webstorm" => &["WebStorm.app"],
        "datagrip" => &["DataGrip.app"],
        "pycharm" => &["PyCharm.app", "PyCharm CE.app"],
        "intellij" => &["IntelliJ IDEA.app", "IntelliJ IDEA CE.app"],
        "androidstudio" => &["Android Studio.app"],
        "phpstorm" => &["PhpStorm.app"],
        "goland" => &["GoLand.app"],
        "clion" => &["CLion.app"],
        "rider" => &["Rider.app"],
        "rubymine" => &["RubyMine.app"],
        "fleet" => &["Fleet.app"],
        "void" => &["Void.app"],
        "positron" => &["Positron.app"],
        "trae" => &["Trae.app"],
        "xcode" => &["Xcode.app"],
        _ => &[],
    }
}

fn spawn_detached(bin: &Path, args: &[&str]) -> std::io::Result<()> {
    Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

fn spawn_windows_start(bin: &Path, folder_str: &str) -> bool {
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/c", "start", "", &bin.to_string_lossy(), folder_str]);
    crate::hide_command_window(&mut cmd);
    cmd.spawn().is_ok()
}

fn launch_terminal_session(folder_path: &Path, cli_command: Option<&str>) -> LaunchResult {
    let clean_cmd = cli_command.unwrap_or("").trim();
    let folder_str = folder_path.to_string_lossy().to_string();

    #[cfg(target_os = "windows")]
    {
        let (ps_bin, is_pwsh7) = crate::process::find_windows_powershell(None);
        let formatted_cli = (!clean_cmd.is_empty())
            .then(|| crate::process::format_windows_powershell_command(clean_cmd, is_pwsh7));

        if let Some(wt) = find_executable_in_path("wt") {
            let mut cmd = Command::new(&wt);
            cmd.args(["-d", &folder_str]);
            if let Some(ref cli_ps) = formatted_cli {
                cmd.arg(&ps_bin)
                    .args(["-NoLogo", "-NoExit", "-Command", cli_ps]);
            }
            if cmd
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                return LaunchResult {
                    success: true,
                    ide: "terminal".to_string(),
                    message: format!(
                        "Opened {} in Windows Terminal.",
                        if clean_cmd.is_empty() {
                            "Terminal"
                        } else {
                            clean_cmd
                        }
                    ),
                    command_used: Some("wt".to_string()),
                    url_scheme_used: false,
                };
            }
        }

        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let escaped_folder = folder_str.replace('\'', "''");
        let ps_cmd = match formatted_cli {
            Some(cli_ps) => format!("Set-Location '{escaped_folder}'; {cli_ps}"),
            None => format!("Set-Location '{escaped_folder}'"),
        };
        let mut fallback = Command::new(&ps_bin);
        fallback
            .current_dir(folder_path)
            .args(["-NoLogo", "-NoExit", "-Command", &ps_cmd]);
        std::os::windows::process::CommandExt::creation_flags(&mut fallback, CREATE_NEW_CONSOLE);
        if fallback.spawn().is_ok() {
            return LaunchResult {
                success: true,
                ide: "terminal".to_string(),
                message: if is_pwsh7 {
                    "Opened PowerShell 7.".to_string()
                } else {
                    "Opened PowerShell.".to_string()
                },
                command_used: Some(if is_pwsh7 { "pwsh" } else { "powershell" }.to_string()),
                url_scheme_used: false,
            };
        }
    }

    #[cfg(target_os = "macos")]
    {
        if clean_cmd.is_empty() {
            if Command::new("open")
                .args(["-a", "Terminal", &folder_str])
                .spawn()
                .is_ok()
            {
                return LaunchResult {
                    success: true,
                    ide: "terminal".to_string(),
                    message: "Opened macOS Terminal.".to_string(),
                    command_used: Some("Terminal.app".to_string()),
                    url_scheme_used: false,
                };
            }
        } else {
            let script = format!(
                "tell application \"Terminal\" to do script \"cd \\\"{}\\\" && {}\"\ntell application \"Terminal\" to activate",
                folder_str.replace('"', "\\\""),
                clean_cmd.replace('"', "\\\"")
            );
            if Command::new("osascript")
                .args(["-e", &script])
                .spawn()
                .is_ok()
            {
                return LaunchResult {
                    success: true,
                    ide: "terminal".to_string(),
                    message: format!("Opened {clean_cmd} in macOS Terminal."),
                    command_used: Some("Terminal.app".to_string()),
                    url_scheme_used: false,
                };
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let candidates: Vec<(&str, Vec<String>)> = vec![
            (
                "x-terminal-emulator",
                if clean_cmd.is_empty() {
                    vec![]
                } else {
                    vec![
                        "-e".into(),
                        format!("bash -c \"cd '{folder_str}' && {clean_cmd}; exec bash\""),
                    ]
                },
            ),
            (
                "gnome-terminal",
                if clean_cmd.is_empty() {
                    vec![format!("--working-directory={folder_str}")]
                } else {
                    vec![
                        "--".into(),
                        "bash".into(),
                        "-c".into(),
                        format!("cd '{folder_str}' && {clean_cmd}; exec bash"),
                    ]
                },
            ),
            (
                "kitty",
                if clean_cmd.is_empty() {
                    vec!["--directory".into(), folder_str.clone()]
                } else {
                    vec![
                        "--directory".into(),
                        folder_str.clone(),
                        "bash".into(),
                        "-c".into(),
                        format!("{clean_cmd}; exec bash"),
                    ]
                },
            ),
            (
                "alacritty",
                if clean_cmd.is_empty() {
                    vec!["--working-directory".into(), folder_str.clone()]
                } else {
                    vec![
                        "--working-directory".into(),
                        folder_str.clone(),
                        "-e".into(),
                        "bash".into(),
                        "-c".into(),
                        format!("{clean_cmd}; exec bash"),
                    ]
                },
            ),
            (
                "konsole",
                if clean_cmd.is_empty() {
                    vec!["--workdir".into(), folder_str.clone()]
                } else {
                    vec![
                        "--workdir".into(),
                        folder_str.clone(),
                        "-e".into(),
                        "bash".into(),
                        "-c".into(),
                        format!("{clean_cmd}; exec bash"),
                    ]
                },
            ),
        ];

        for (bin, args) in candidates {
            if let Some(found) = find_executable_in_path(bin)
                && Command::new(found)
                    .args(&args)
                    .current_dir(folder_path)
                    .spawn()
                    .is_ok()
            {
                return LaunchResult {
                    success: true,
                    ide: "terminal".to_string(),
                    message: format!("Opened in {bin}."),
                    command_used: Some(bin.to_string()),
                    url_scheme_used: false,
                };
            }
        }
    }

    LaunchResult {
        success: false,
        ide: "terminal".to_string(),
        message: "Could not detect an available terminal emulator.".to_string(),
        command_used: None,
        url_scheme_used: false,
    }
}

fn launch_file_explorer(folder_path: &Path) -> LaunchResult {
    let res = {
        #[cfg(target_os = "windows")]
        {
            Command::new("explorer.exe").arg(folder_path).spawn()
        }
        #[cfg(target_os = "macos")]
        {
            Command::new("open").arg(folder_path).spawn()
        }
        #[cfg(target_os = "linux")]
        {
            Command::new("xdg-open").arg(folder_path).spawn()
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        {
            open::that(folder_path)
        }
    };

    match res {
        Ok(_) => LaunchResult {
            success: true,
            ide: "explorer".to_string(),
            message: format!("Opened {} in File Manager.", folder_path.display()),
            command_used: None,
            url_scheme_used: false,
        },
        Err(e) => LaunchResult {
            success: false,
            ide: "explorer".to_string(),
            message: e.to_string(),
            command_used: None,
            url_scheme_used: false,
        },
    }
}

pub fn launch_ide(ide_id: &str, folder_path: &Path) -> LaunchResult {
    let resolved =
        crate::canonicalize_clean(folder_path).unwrap_or_else(|_| folder_path.to_path_buf());
    if !resolved.exists() {
        return LaunchResult {
            success: false,
            ide: ide_id.to_string(),
            message: format!("Folder does not exist: \"{}\"", resolved.display()),
            command_used: None,
            url_scheme_used: false,
        };
    }

    let clean_id: String = ide_id
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if clean_id == "terminal" {
        return launch_terminal_session(&resolved, None);
    }
    if clean_id == "explorer" || clean_id == "finder" {
        return launch_file_explorer(&resolved);
    }

    let Some(ide) = find_ide(ide_id) else {
        return LaunchResult {
            success: false,
            ide: ide_id.to_string(),
            message: format!("Unknown IDE: \"{ide_id}\""),
            command_used: None,
            url_scheme_used: false,
        };
    };

    if ide.is_terminal_cli {
        return launch_terminal_session(&resolved, ide.cli_command.or(Some(ide.id)));
    }

    let folder_str = resolved.to_string_lossy().to_string();

    for cmd_name in ide.commands {
        if let Some(found) = find_executable_in_path(cmd_name) {
            let launched = if cfg!(windows) {
                spawn_windows_start(&found, &folder_str)
            } else {
                spawn_detached(&found, &[&folder_str]).is_ok()
            };
            if launched {
                return LaunchResult {
                    success: true,
                    ide: ide.id.to_string(),
                    message: format!("Opened project in {}.", ide.name),
                    command_used: Some(found.to_string_lossy().to_string()),
                    url_scheme_used: false,
                };
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        for win_path in windows_known_paths(ide.id) {
            if win_path.exists() && spawn_windows_start(&win_path, &folder_str) {
                return LaunchResult {
                    success: true,
                    ide: ide.id.to_string(),
                    message: format!("Opened project in {}.", ide.name),
                    command_used: Some(win_path.to_string_lossy().to_string()),
                    url_scheme_used: false,
                };
            }
        }

        if ide.category == IdeCategory::Jetbrains
            && let Some(tb) = find_jetbrains_toolbox_binary(ide.id)
            && spawn_windows_start(&tb, &folder_str)
        {
            return LaunchResult {
                success: true,
                ide: ide.id.to_string(),
                message: format!("Opened project in {} (Toolbox).", ide.name),
                command_used: Some(tb.to_string_lossy().to_string()),
                url_scheme_used: false,
            };
        }
    }

    #[cfg(target_os = "macos")]
    {
        let home = dirs::home_dir().unwrap_or_default();
        for app_name in mac_app_names(ide.id) {
            let sys_app = Path::new("/Applications").join(app_name);
            let usr_app = home.join("Applications").join(app_name);
            if (sys_app.exists() || usr_app.exists())
                && Command::new("open")
                    .args(["-a", app_name, &folder_str])
                    .spawn()
                    .is_ok()
            {
                return LaunchResult {
                    success: true,
                    ide: ide.id.to_string(),
                    message: format!("Opened project in {}.", ide.name),
                    command_used: Some((*app_name).to_string()),
                    url_scheme_used: false,
                };
            }
        }
    }

    if let Some(url) = build_url_scheme(ide.id, &resolved)
        && open::that(&url).is_ok()
    {
        return LaunchResult {
            success: true,
            ide: ide.id.to_string(),
            message: format!(
                "Dispatched open request to {} via protocol handler.",
                ide.name
            ),
            command_used: None,
            url_scheme_used: true,
        };
    }

    LaunchResult {
        success: false,
        ide: ide.id.to_string(),
        message: format!(
            "{} executable could not be found in PATH or standard installation locations.",
            ide.name
        ),
        command_used: None,
        url_scheme_used: false,
    }
}
