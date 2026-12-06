//! `lox config diff` end to end, on a made-up greenhouse config before and
//! after one change (`tests/fixtures/config_diff`, see its README): the text
//! stories in both directions, the page the browser gets, the JSON, and when
//! the browser must stay closed.

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config_diff")
}

/// A browser that must never run: if lox calls it, the command fails.
const NO_BROWSER: &str = "lox-test-browser-must-not-run";

/// `lox config diff` in the fixture directory, with a private HOME.
fn diff(home: &tempfile::TempDir, args: &[&str]) -> Command {
    let mut cmd = Command::cargo_bin("lox").unwrap();
    cmd.env("HOME", home.path())
        .env("LOX_CONFIG", home.path().join("config.yaml"))
        .env("BROWSER", NO_BROWSER)
        .env("NO_COLOR", "1")
        .current_dir(fixtures())
        .args(["config", "diff"])
        .args(args);
    cmd
}

fn run(home: &tempfile::TempDir, args: &[&str]) -> (String, String) {
    let out = diff(home, args).output().unwrap();
    let (o, e) = (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    );
    assert!(
        out.status.success(),
        "lox config diff {args:?} failed\n{o}\n{e}"
    );
    (o, e)
}

#[test]
fn text_tells_what_the_change_does() {
    let home = tempfile::tempdir().unwrap();
    let (out, _) = run(&home, &["--text", "before.Loxone", "after.Loxone"]);
    let stories = &out[..out.find("\nDetails").expect("a Details section")];
    insta::assert_snapshot!(stories, @r"
    before.Loxone → after.Loxone

    = 5 added · 1 removed · 1 parameter · wires +15 −6

    What it does
    ━━━━━━━━━━━━

    Story 1  ✚ Pumpe Freigabe, Störung, Übertemperatur
      ▸ Umwälzpumpe (Schaltaktor Gewächshaus).I
          ⇒ now only if also: NOT Übertemperatur
          before Heizregler.Q
          after  Pumpe Freigabe ✚ (AND)
                 ├─ Heizregler.Q
                 └─ NOT Übertemperatur ✚ (2Point: Target 35 · Hysteresis 2)
                    └─ Input: Raumtemperatur.Q
      ▸ Warnleuchte (Schaltaktor Gewächshaus).I
          ⇒ now also when: Übertemperatur
          before Wassermelder.Q
          after  Störung ✚ (OR)
                 ├─ Wassermelder.Q
                 └─ Übertemperatur ✚ (see above)

    Story 2  ✖ Nachlauf
      ▸ Ventil Beet (Schaltaktor Gewächshaus).I
          ⇒ no longer through Nachlauf (Monoflop)
          before Nachlauf ✖ (Monoflop: Duration 300)
                 └─ Trg: Bewässerung Freigabe.Q
          after  Bewässerung Freigabe.Q

    Story 3  ✚ Wetter Sperre
      ▸ Bewässerung Freigabe.I2   [Bewässerung]
          ⇒ now only if also: NOT Wind.Q
          before NOT Regen.Q
          after  NOT Wetter Sperre ✚ (OR)
                 ├─ Regen.Q
                 └─ Wind.Q

    Story 4  ✚ Sollwert Auswahl
      ▸ Heizregler.Target   [Heizung]
          ⇒ was always Sollwert Komfort.Q; now Sollwert Frostschutz.Q while Urlaub.Q
          before Sollwert Komfort.Q
          after  Sollwert Auswahl ✚ (multiplexer)
                 ├─ while Urlaub.Q: Sollwert Frostschutz.Q
                 └─ otherwise: Sollwert Komfort.Q

    Settings
      ~ Heizregler · Hysteresis  1 → 0.5
    ");
    // the details follow, page by page, with inverted inputs as NOT
    let details = &out[out.find("\nDetails").unwrap()..];
    for line in [
        "Heizung",
        "Bewässerung",
        "+ block  Pumpe Freigabe (And)",
        "- block  Nachlauf (Monoflop)",
        "+ wire   Übertemperatur.Q → NOT Pumpe Freigabe.I2",
        "- wire   Regen.Q → NOT Bewässerung Freigabe.I2",
        "~ param  Heizregler · Hysteresis  1 → 0.5",
    ] {
        assert!(details.contains(line), "missing {line:?} in\n{details}");
    }
}

#[test]
fn text_backwards_tells_what_was_taken_away() {
    let home = tempfile::tempdir().unwrap();
    let (out, _) = run(&home, &["-t", "after.Loxone", "before.Loxone"]);
    let said: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('▸') || l.starts_with('⇒') || l.starts_with("Story"))
        .collect();
    insta::assert_snapshot!(said.join("\n"), @r"
    Story 1  ✖ Pumpe Freigabe, Störung, Übertemperatur
    ▸ Umwälzpumpe (Schaltaktor Gewächshaus).I
    ⇒ no longer needs: NOT Übertemperatur
    ▸ Warnleuchte (Schaltaktor Gewächshaus).I
    ⇒ no longer when: Übertemperatur
    Story 2  ✚ Nachlauf
    ▸ Ventil Beet (Schaltaktor Gewächshaus).I
    ⇒ now through Nachlauf (Monoflop)
    Story 3  ✖ Wetter Sperre
    ▸ Bewässerung Freigabe.I2   [Bewässerung]
    ⇒ no longer needs: NOT Wind.Q
    Story 4  ✖ Sollwert Auswahl
    ▸ Heizregler.Target   [Heizung]
    ⇒ now always Sollwert Komfort.Q; was Sollwert Frostschutz.Q while Urlaub.Q
    ");
    assert!(out.contains("~ Heizregler · Hysteresis  0.5 → 1"), "{out}");
}

#[test]
fn json_carries_the_stories_and_never_opens_the_browser() {
    let home = tempfile::tempdir().unwrap();
    let (out, _) = run(&home, &["-o", "json", "before.Loxone", "after.Loxone"]);
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(v["old"], "before.Loxone");
    assert_eq!(v["new"], "after.Loxone");
    let stories = v["explained"]["stories"].as_array().expect("stories");
    assert_eq!(stories.len(), 4);
    let summaries: Vec<(&str, &str)> = stories
        .iter()
        .flat_map(|s| s["effects"].as_array().unwrap())
        .map(|e| {
            (
                e["target"].as_str().unwrap(),
                e["summary"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert!(summaries.contains(&(
        "Umwälzpumpe (Schaltaktor Gewächshaus).I",
        "now only if also: NOT Übertemperatur"
    )));
    assert!(summaries.contains(&("Bewässerung Freigabe.I2", "now only if also: NOT Wind.Q")));
    let changes = v["changes"].as_array().expect("changes");
    assert!(changes.iter().any(|c| {
        c["text"]
            .as_str()
            .is_some_and(|t| t.contains("Nachlauf (Monoflop)"))
    }));
}

#[test]
fn layout_only_change_opens_nothing() {
    let home = tempfile::tempdir().unwrap();
    // the same logic with the controller moved one grid step to the right
    let before = std::fs::read_to_string(fixtures().join("before.Loxone")).unwrap();
    let at = before.find("Title=\"Heizregler\"").unwrap();
    let moved = format!(
        "{}{}",
        &before[..at],
        before[at..].replacen("Px=\"4800\"", "Px=\"4896\"", 1)
    );
    assert_ne!(moved, before);
    let path = home.path().join("moved.Loxone");
    std::fs::write(&path, moved).unwrap();
    let (out, _) = run(&home, &["before.Loxone", path.to_str().unwrap()]);
    assert!(
        out.contains("No logic changes (layout or metadata only)."),
        "{out}"
    );
    let (same, _) = run(&home, &["after.Loxone", "after.Loxone"]);
    assert!(same.contains("No logic changes"), "{same}");
}

#[test]
fn a_browser_that_fails_still_shows_the_diff() {
    let home = tempfile::tempdir().unwrap();
    let out = diff(&home, &["before.Loxone", "after.Loxone"])
        .output()
        .unwrap();
    assert!(out.status.success(), "a missing browser is not the end");
    let (o, e) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(e.contains("Could not open the browser"), "{e}");
    assert!(e.contains(NO_BROWSER), "{e}");
    assert!(o.contains("now only if also: NOT Übertemperatur"), "{o}");
}

#[test]
fn a_pipe_gets_the_text_without_asking_for_a_browser() {
    let home = tempfile::tempdir().unwrap();
    // no $BROWSER and stdout is a pipe: nobody is there to look at a page
    let out = diff(&home, &["before.Loxone", "after.Loxone"])
        .env_remove("BROWSER")
        .output()
        .unwrap();
    let (o, e) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(out.status.success(), "{e}");
    assert!(o.contains("What it does"), "{o}");
    assert!(!e.contains("opened"), "{e}");
}

/// A `$BROWSER` script that keeps the page it is given as its last argument.
#[cfg(unix)]
fn catcher(home: &tempfile::TempDir) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let caught = home.path().join("caught.html");
    let script = home.path().join("browser.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nfor last; do :; done\ncp \"$last\" '{}'\n",
            caught.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, caught)
}

/// The page the browser gets, caught by a `$BROWSER` script.
#[cfg(unix)]
fn page(home: &tempfile::TempDir, old: &str, new: &str) -> (String, String) {
    let (script, caught) = catcher(home);
    let out = diff(home, &[old, new])
        .env("BROWSER", &script)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    assert!(
        out.stdout.is_empty(),
        "the browser variant prints nothing on stdout"
    );
    (
        std::fs::read_to_string(&caught).expect("the browser got a page"),
        err,
    )
}

#[cfg(unix)]
#[test]
fn browser_gets_the_drawn_pages_and_the_stories() {
    let home = tempfile::tempdir().unwrap();
    let (html, err) = page(&home, "before.Loxone", "after.Loxone");
    assert!(
        err.contains("before.Loxone → after.Loxone: opened"),
        "{err}"
    );
    let count = |pat: &str| html.matches(pat).count();

    // self-contained: no remote scripts, styles or images
    for remote in ["src=\"http", "href=\"http", "<link", "@import"] {
        assert_eq!(count(remote), 0, "{remote} in a page meant to work offline");
    }
    // both changed pages drawn, in config order, with the four stories beside them
    let heizung = html.find("<h2>Heizung</h2>").expect("Heizung drawn");
    let garten = html
        .find("<h2>Bewässerung</h2>")
        .expect("Bewässerung drawn");
    assert!(heizung < garten);
    assert_eq!(count("<section class=\"page\""), 2);
    assert_eq!(count("<article class=\"story\""), 4);
    for n in 1..=4 {
        assert!(
            html.contains(&format!("data-n=\"{n}\"")),
            "story {n} has no card"
        );
    }
    // blocks: 5 new, the removed monoflop as a ghost, the retuned controller
    assert_eq!(count("class=\"b add fn\""), 5);
    assert_eq!(count("class=\"b del fn\""), 1);
    assert_eq!(count("class=\"b chg fn\""), 1);
    let ghost = &html[html.find("class=\"b del fn\"").unwrap()..];
    assert!(ghost[..ghost.find("</g>").unwrap()].contains("Nachlauf"));
    // wires as counted in the summary, and the three wires into inverted inputs
    assert_eq!(count("class=\"w add\""), 15);
    assert_eq!(count("class=\"w del\""), 6);
    assert_eq!(count("class=\"inv\""), 3);
    // a block belongs to the story it changes: clicking story 4 finds the multiplexer
    let mux = html
        .find("<title>Sollwert Auswahl (AnalogMultiplexer2)")
        .unwrap();
    let tag = &html[html[..mux].rfind("<g ").unwrap()..mux];
    assert!(tag.contains("data-s=\"4\""), "{tag}");
    // the stories read the same as in the terminal
    for said in [
        "now only if also: NOT Übertemperatur",
        "now also when: Übertemperatur",
        "no longer through Nachlauf (Monoflop)",
        "now only if also: NOT Wind.Q",
        "was always Sollwert Komfort.Q; now Sollwert Frostschutz.Q while Urlaub.Q",
    ] {
        assert!(html.contains(said), "the page does not say {said:?}");
    }
    assert!(html.contains("Hysteresis"), "the setting change is missing");
    // every input drawn as a circuit before and after: 5 inputs, both sides
    assert_eq!(count("<svg class=\"dg\""), 10);
    // NOT bubbles: Übertemperatur into the pump, Regen before and the
    // weather lock after into the irrigation release
    assert_eq!(count("class=\"dneg\""), 3);
    assert!(
        html.contains("class=\"dn gate add\""),
        "new gates drawn green"
    );
    assert!(html.contains(">MUX</text>"), "the multiplexer is drawn");
    assert!(
        html.contains("class=\"dn box del\""),
        "the removed monoflop is drawn red"
    );
    assert!(html.contains("<p class=\"sum\">now only if also: NOT Übertemperatur</p>"));
    check_script(&html);
}

#[cfg(unix)]
#[test]
fn browser_variable_takes_a_list_and_arguments() {
    let home = tempfile::tempdir().unwrap();
    let (script, caught) = catcher(&home);
    // the first browser is missing, the second takes a flag and %s
    let list = format!("{NO_BROWSER}:{} --new-window %s", script.display());
    let out = diff(&home, &["before.Loxone", "after.Loxone"])
        .env("BROWSER", list)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "the page opened, so no text");
    let html = std::fs::read_to_string(caught).expect("the second browser got the page");
    assert!(html.starts_with("<!doctype html>"));
}

#[cfg(unix)]
#[test]
fn browser_page_backwards_draws_the_new_blocks_as_ghosts() {
    let home = tempfile::tempdir().unwrap();
    let (html, _) = page(&home, "after.Loxone", "before.Loxone");
    assert_eq!(html.matches("class=\"b del fn\"").count(), 5);
    assert_eq!(html.matches("class=\"b add fn\"").count(), 1);
    assert!(html.contains("no longer needs: NOT Übertemperatur"));
}

/// The page's script parses, when Node is around to say so.
#[cfg(unix)]
fn check_script(html: &str) {
    let js = &html[html.find("<script>").unwrap() + 8..html.rfind("</script>").unwrap()];
    assert!(
        js.contains("addEventListener"),
        "the page has no interaction"
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("page.js");
    std::fs::write(&file, js).unwrap();
    match std::process::Command::new("node")
        .arg("--check")
        .arg(&file)
        .output()
    {
        Ok(out) => assert!(
            out.status.success(),
            "the page's script does not parse:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(_) => eprintln!("node not found; the page's script is not syntax-checked"),
    }
}
