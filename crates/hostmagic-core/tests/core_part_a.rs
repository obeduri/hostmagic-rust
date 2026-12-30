use hostmagic_core::autostart::{
    format_linux_desktop_entry, format_macos_plist, resolve_autostart_command,
};
use hostmagic_core::detector::{detect_package_manager, detect_services, is_likely_monorepo_root};
use hostmagic_core::hosts::{
    extract_hostmagic_blocks, format_block, remove_hosts_content, update_hosts_content,
};
use hostmagic_core::ide::{build_url_scheme, find_ide, launch_ide, supported_ides};
use hostmagic_core::port::allocate_unique_ports;
use hostmagic_core::registry::{
    delete_custom_route_in, get_known_projects_with, load_app_settings_in, load_custom_routes_in,
    load_registry_in, read_app_lock_in, read_gateway_runtime_in, register_project_in_dir,
    remove_app_lock_in, remove_gateway_runtime_in, save_app_settings_in,
    set_project_autostart_in_dir, unregister_project_in_dir, upsert_custom_route_in,
    write_app_lock_in, write_gateway_runtime_in,
};
use hostmagic_core::types::{
    AppLockInfo, AppSettings, AppTheme, CustomRouteEntry, DebugTunnelTarget, GatewayRuntimeInfo,
    HostmagicConfig, ServiceConfig, ServiceType,
};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[test]
fn hosts_format_block_deduplicates_and_wraps_markers() {
    let domains = vec![
        "app.test".to_string(),
        "api.test-proj.test".to_string(),
        "app.test".to_string(),
    ];
    let formatted = format_block("test-proj", &domains, Some("\n"));
    assert!(formatted.contains("# BEGIN hostmagic:test-proj"));
    assert!(formatted.contains("127.0.0.1  app.test"));
    assert!(formatted.contains("127.0.0.1  api.test-proj.test"));
    assert_eq!(formatted.matches("127.0.0.1  app.test").count(), 1);
    assert!(formatted.contains("# END hostmagic:test-proj"));
}

#[test]
fn hosts_update_and_remove_preserves_other_projects_and_eol() {
    let initial = "127.0.0.1 localhost\r\n::1 localhost\r\n";
    let updated = update_hosts_content(initial, "test-proj", &["test-proj.test".into()]);
    assert!(updated.contains("127.0.0.1 localhost"));
    assert!(updated.contains("# BEGIN hostmagic:test-proj"));
    assert!(updated.contains("127.0.0.1  test-proj.test"));
    assert!(updated.contains("\r\n"));

    let updated_again = update_hosts_content(&updated, "test-proj", &["new.test-proj.test".into()]);
    assert!(updated_again.contains("127.0.0.1  new.test-proj.test"));
    assert!(!updated_again.contains("127.0.0.1  test-proj.test"));
    assert_eq!(
        updated_again.matches("# BEGIN hostmagic:test-proj").count(),
        1
    );

    let multi = update_hosts_content(&updated_again, "other-proj", &["other.test".into()]);
    assert!(multi.contains("hostmagic:test-proj"));
    assert!(multi.contains("hostmagic:other-proj"));

    let blocks = extract_hostmagic_blocks(&multi);
    assert_eq!(blocks.len(), 2);

    let cleaned_one = remove_hosts_content(&multi, Some("test-proj"));
    assert!(!cleaned_one.contains("hostmagic:test-proj"));
    assert!(cleaned_one.contains("hostmagic:other-proj"));
    assert!(cleaned_one.contains("127.0.0.1 localhost"));

    let cleaned_all = remove_hosts_content(&multi, Some("*"));
    assert!(!cleaned_all.contains("hostmagic"));
    assert!(cleaned_all.contains("127.0.0.1 localhost"));
}

#[test]
fn port_allocator_picks_unique_high_ephemeral_ports() {
    let ports = allocate_unique_ports(4, &[]);
    assert_eq!(ports.len(), 4);
    let set: HashSet<u16> = ports.iter().copied().collect();
    assert_eq!(set.len(), 4);
    for p in ports {
        assert!(p >= 40000);
        assert!(p != 3000 && p != 3001 && p != 5173);
    }
}

#[test]
fn detector_handles_fullstack_monorepo_and_standalone_root() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    // Multi-service frontend/ + backend/
    fs::create_dir_all(root.join("frontend")).unwrap();
    fs::create_dir_all(root.join("backend")).unwrap();
    fs::write(root.join("pnpm-lock.yaml"), "lockfileVersion: 9.0").unwrap();
    fs::write(
        root.join("frontend/package.json"),
        r#"{"name":"web","scripts":{"dev":"next dev"},"dependencies":{"next":"15.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("backend/package.json"),
        r#"{"name":"api","scripts":{"dev":"tsx watch src/index.ts"},"dependencies":{"hono":"4.0.0"}}"#,
    )
    .unwrap();

    assert_eq!(detect_package_manager(&root.join("frontend"), root), "pnpm");
    let detected = detect_services(root, "myapp", "test");
    assert_eq!(detected.len(), 2);
    assert_eq!(detected[0].service_type, ServiceType::Frontend);
    assert_eq!(detected[0].suggested_domain, "myapp.test");
    assert_eq!(detected[0].detected_command, "pnpm dev");
    assert_eq!(detected[1].service_type, ServiceType::Backend);
    assert_eq!(detected[1].suggested_domain, "backend.myapp.test");

    // Monorepo root detection
    fs::write(root.join("turbo.json"), "{}").unwrap();
    assert!(is_likely_monorepo_root(root));

    // Standalone root app with entry file fallback
    let standalone = TempDir::new().unwrap();
    fs::write(
        standalone.path().join("package.json"),
        r#"{"name":"@scope/solo-api","dependencies":{"express":"4.19.0"}}"#,
    )
    .unwrap();
    fs::write(standalone.path().join("server.js"), "console.log('hi')").unwrap();
    let solo = detect_services(standalone.path(), "solo", "test");
    assert_eq!(solo.len(), 1);
    assert_eq!(solo[0].relative_path, ".");
    assert_eq!(solo[0].name, "solo-api");
    assert_eq!(solo[0].suggested_domain, "solo.test");
    assert_eq!(solo[0].detected_command, "node server.js");
}

#[test]
fn registry_roundtrips_node_compatible_projects_custom_routes_and_settings() {
    let base = TempDir::new().unwrap();
    let proj_dir = TempDir::new().unwrap();

    let config = HostmagicConfig {
        schema: None,
        name: "alpha".to_string(),
        tld: Some("test".to_string()),
        autostart: Some(false),
        icon: Some("globe".to_string()),
        color: Some("#d93200".to_string()),
        services: vec![ServiceConfig {
            name: "web".to_string(),
            path: ".".to_string(),
            service_type: ServiceType::Frontend,
            domain: "alpha.test".to_string(),
            command: "npm run dev".to_string(),
            port_env_var: None,
            port: Some(44123),
            custom_env: None,
        }],
    };
    fs::write(
        proj_dir.path().join(".hostmagic.json"),
        serde_json::to_string_pretty(&config).unwrap(),
    )
    .unwrap();

    let reg = register_project_in_dir(base.path(), &config, proj_dir.path()).unwrap();
    assert_eq!(reg.name, "alpha");
    assert_eq!(load_registry_in(base.path()).projects.len(), 1);

    assert!(set_project_autostart_in_dir(base.path(), "alpha", true).unwrap());
    let known = get_known_projects_with(base.path(), None, None);
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].autostart, Some(true));

    // Hosts fallback discovery
    let hosts_file = base.path().join("hosts");
    fs::write(
        &hosts_file,
        "# BEGIN hostmagic:beta\n127.0.0.1  beta.test\n# END hostmagic:beta\n",
    )
    .unwrap();
    let known_with_hosts = get_known_projects_with(base.path(), Some(&hosts_file), None);
    assert!(known_with_hosts.iter().any(|p| p.name == "beta"));

    assert!(unregister_project_in_dir(base.path(), "alpha").unwrap());
    assert_eq!(load_registry_in(base.path()).projects.len(), 0);

    // Custom routes persistence
    upsert_custom_route_in(
        base.path(),
        CustomRouteEntry {
            project_name: "docs".to_string(),
            service_name: "docs".to_string(),
            domain: "docs.test".to_string(),
            target_port: 48000,
            service_type: "custom".to_string(),
            created_at: 100,
        },
    )
    .unwrap();
    assert_eq!(load_custom_routes_in(base.path()).len(), 1);
    let removed = delete_custom_route_in(base.path(), Some("docs.test"), None).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(load_custom_routes_in(base.path()).len(), 0);

    // AppSettings, GatewayRuntimeInfo, AppLockInfo
    assert!(!AppSettings::default().close_to_tray);
    let empty_parsed: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(!empty_parsed.close_to_tray);

    let settings = AppSettings {
        theme: AppTheme::Dark,
        gateway_port: 8080,
        oauth_port: 3001,
        close_to_tray: false,
        start_minimized: true,
        auto_check_updates: false,
        debug_mode: true,
        debug_tunnel_target: DebugTunnelTarget::Localhost3000,
    };
    save_app_settings_in(base.path(), &settings).unwrap();
    assert_eq!(load_app_settings_in(base.path()), settings);
    let debug_ep = hostmagic_core::tunnel::CloudEndpoints::from_settings(&settings);
    assert_eq!(debug_ep.auth_web_url, "http://localhost:3000");
    assert_eq!(debug_ep.api_base_url, "http://localhost:3000");

    let gw = GatewayRuntimeInfo {
        port: 8080,
        oauth_port: 3001,
        pid: 4242,
        mode: "app".to_string(),
        pfctl_active: false,
    };
    write_gateway_runtime_in(base.path(), &gw).unwrap();
    assert_eq!(read_gateway_runtime_in(base.path()), Some(gw));
    remove_gateway_runtime_in(base.path(), 4242).unwrap();
    assert_eq!(read_gateway_runtime_in(base.path()), None);

    let lock = AppLockInfo {
        pid: 999,
        control_port: 55112,
    };
    write_app_lock_in(base.path(), &lock).unwrap();
    assert_eq!(read_app_lock_in(base.path()), Some(lock));
    remove_app_lock_in(base.path(), 999).unwrap();
    assert_eq!(read_app_lock_in(base.path()), None);
}

#[test]
fn ide_catalog_and_autostart_formatting_cover_all_targets() {
    let ides = supported_ides();
    assert!(ides.len() >= 29);
    for id in [
        "antigravity",
        "claude",
        "codex",
        "vscode",
        "cursor",
        "zed",
        "sublime",
        "notepadplusplus",
        "visualstudio",
        "webstorm",
        "datagrip",
        "pycharm",
        "terminal",
        "explorer",
    ] {
        assert!(find_ide(id).is_some(), "Missing IDE {id}");
    }

    let scheme = build_url_scheme("vscode", Path::new("/tmp/my-app")).unwrap();
    assert!(scheme.starts_with("vscode://file/"));

    let bad = launch_ide(
        "vscode",
        Path::new("/definitely/missing/hostmagic_nonexistent_dir"),
    );
    assert!(!bad.success);

    let cmd = resolve_autostart_command(
        Some(Path::new("/usr/bin/hostmagic-app")),
        Some(Path::new("/usr/bin/hm")),
    );
    assert_eq!(cmd, vec!["/usr/bin/hostmagic-app", "--minimized"]);

    let plist = format_macos_plist(&cmd, Path::new("/Users/dev/.hostmagic"));
    assert!(plist.contains("com.hostmagic.gateway"));
    assert!(plist.contains("--minimized"));

    let desktop = format_linux_desktop_entry("\"/usr/bin/hostmagic-app\" --minimized");
    assert!(desktop.contains("X-GNOME-Autostart-enabled=true"));
    assert!(desktop.contains("Hostmagic Gateway"));
}

#[test]
fn windows_autostart_registry_query_matches_system_without_console_spawns() {
    let mut std_cmd = std::process::Command::new("echo");
    let _ = hostmagic_core::hide_command_window(&mut std_cmd);
    let mut async_cmd = tokio::process::Command::new("echo");
    let _ = hostmagic_core::hide_tokio_command_window(&mut async_cmd);

    use hostmagic_core::autostart::is_windows_startup_approved_disabled;
    assert!(!is_windows_startup_approved_disabled(&[]));
    assert!(!is_windows_startup_approved_disabled(&[
        0x02, 0x00, 0x00, 0x00
    ]));
    assert!(is_windows_startup_approved_disabled(&[
        0x03, 0x00, 0x00, 0x00
    ]));
    assert!(is_windows_startup_approved_disabled(&[
        0x01, 0x00, 0x00, 0x00
    ]));

    #[cfg(target_os = "windows")]
    {
        use hostmagic_core::autostart::{is_autostart_enabled, windows_hkcu_value_exists};

        assert!(!windows_hkcu_value_exists(
            r"Software\Hostmagic\NonExistentSubkey_Test",
            "Hostmagic"
        ));
        assert!(!windows_hkcu_value_exists(
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "HostmagicNonExistentTestValue_98765"
        ));

        let mut cmd = std::process::Command::new("reg");
        cmd.args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "Hostmagic",
        ]);
        hostmagic_core::hide_command_window(&mut cmd);
        let reg_exists = cmd.output().is_ok_and(|o| {
            o.status.success() && String::from_utf8_lossy(&o.stdout).contains("Hostmagic")
        });
        let approved_disabled = hostmagic_core::win_reg_read_binary(
            hostmagic_core::WinRegRoot::CurrentUser,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
            "Hostmagic",
        )
        .is_some_and(|b| is_windows_startup_approved_disabled(&b));
        assert_eq!(is_autostart_enabled(), reg_exists && !approved_disabled);
    }
}
