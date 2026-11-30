use hostmagic_cli::{Commands, format_concrete_banner, parse_cli_args};

#[test]
fn cli_parses_all_commands_and_aliases() {
    let dev = parse_cli_args(["hm", "dev", "--port", "8080"]).unwrap();
    assert!(matches!(
        dev.command,
        Some(Commands::Run {
            port: Some(8080),
            oauth_port: None
        })
    ));

    let init = parse_cli_args(["hm", "init", "-y", "-n", "demo", "-t", "local"]).unwrap();
    assert!(matches!(
        init.command,
        Some(Commands::Init {
            yes: true,
            name: Some(_),
            tld: Some(_)
        })
    ));

    let rs_flag = parse_cli_args(["hm", "--rs"]).unwrap();
    assert!(rs_flag.refresh_settings);

    let host_flag = parse_cli_args(["hm", "-H", "-e", "code"]).unwrap();
    assert!(host_flag.hostfile);
    assert_eq!(host_flag.editor.as_deref(), Some("code"));

    let gui = parse_cli_args(["hm", "gui"]).unwrap();
    assert!(matches!(gui.command, Some(Commands::Gui)));
}

#[test]
fn concrete_banner_renders_boxed_sections() {
    let rendered = format_concrete_banner(&[
        vec!["  [H] Hostmagic [my-app]".into()],
        vec!["  • [FRONTEND] web: http://my-app.test".into()],
    ]);
    assert!(rendered.contains('┌'));
    assert!(rendered.contains('├'));
    assert!(rendered.contains('└'));
    assert!(rendered.contains("http://my-app.test"));
}
