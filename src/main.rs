mod blocks;
mod convert;
mod helpers;
mod sprites;

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value as V};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};
type Ini = BTreeMap<String, String>;

fn ini(path: &Path) -> Result<Ini> {
    let mut map = Ini::new();
    let mut section = String::new();
    for line in fs::read_to_string(path)?
        .trim_start_matches('\u{feff}')
        .lines()
    {
        let s = line.trim();
        if s.is_empty() || s.starts_with(['#', ';']) {
            continue;
        }
        if s.starts_with('[') && s.ends_with(']') {
            section = s[1..s.len() - 1].to_lowercase();
            continue;
        }
        if let Some((k, v)) = s.split_once('=') {
            map.insert(
                format!("{}.{}", section, k.trim().to_lowercase()),
                v.trim().to_owned(),
            );
        }
    }
    Ok(map)
}
fn relative(base: &Path, name: &str) -> Result<PathBuf> {
    let p = PathBuf::from(name.replace('\\', "/"));
    ensure!(
        !p.is_absolute()
            && p.components().all(|c| matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )),
        "expected a file in the bot directory"
    );
    let base = base.canonicalize()?;
    let out = base.join(p).canonicalize()?;
    ensure!(out.starts_with(&base), "config path escapes bot directory");
    Ok(out)
}
fn loadout(p: &Path) -> Result<String> {
    let data = ini(p)?;
    let mut result = String::new();
    for (from, to) in [
        ("bot loadout.", "blue_loadout"),
        ("bot loadout orange.", "orange_loadout"),
        ("bot paint blue.", "blue_loadout.paint"),
        ("bot paint orange.", "orange_loadout.paint"),
    ] {
        let mut body = String::new();
        for (k, v) in &data {
            if let Some(id) = k.strip_prefix(from) {
                if id.ends_with("_id") && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    body += &format!(
                        "{id} = {}\n",
                        v.parse::<u32>().with_context(|| format!("invalid {id}"))?
                    );
                }
            }
        }
        if !body.is_empty() {
            result += &format!("[{to}]\n{body}\n")
        }
    }
    ensure!(!result.is_empty(), "no loadout settings");
    Ok(result)
}
fn slug(name: &str) -> String {
    let s = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase();
    if s.is_empty() {
        "scratch".into()
    } else {
        s
    }
}
fn agent(name: &str, cfg: &Ini, looks: bool) -> String {
    let dev = cfg
        .get("details.developer")
        .map(String::as_str)
        .unwrap_or("local");
    let id = format!("{}/{}", slug(dev), slug(name));
    let mut s = format!(
        "[settings]\nname = {}\nagent_id = {}\n",
        json!(name),
        json!(id)
    );
    if looks {
        s += "loadout_file = \"loadout.toml\"\n"
    }
    s+="run_command = \"rlbot-scratch-bridge.exe --sb3 project.sb3\"\nrun_command_linux = \"./rlbot-scratch-bridge --sb3 project.sb3\"\nhivemind = false\n\n[details]\nlanguage = \"Scratch (TurboWarp)\"\n";
    for k in ["description", "developer", "fun_fact", "github"] {
        if let Some(val) = cfg.get(&format!("details.{k}")).filter(|v| !v.is_empty()) {
            let key = if k == "github" { "source_link" } else { k };
            s += &format!("{key} = {}\n", json!(val));
        }
    }
    let tags: Vec<_> = cfg
        .get("details.tags")
        .into_iter()
        .flat_map(|t| t.split(','))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    s + &format!("tags = {}\n", json!(tags))
}
fn migrate(bytes: &[u8], blue: bool) -> Result<(Vec<u8>, V)> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    let mut data = vec![];
    zip.by_name("project.json")?
        .take(32_000_001)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= 32_000_000, "project.json too large");
    let mut project: V = serde_json::from_slice(&data)?;
    let report = convert::convert(&mut project, blue)?;
    let mut out = ZipWriter::new(Cursor::new(vec![]));
    out.start_file("project.json", SimpleFileOptions::default())?;
    serde_json::to_writer(&mut out, &project)?;
    out.start_file(
        format!("{}.svg", convert::BACKDROP),
        SimpleFileOptions::default(),
    )?;
    out.write_all(br#"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="360"/>"#)?;
    Ok((out.finish()?.into_inner(), report))
}
fn run(input: &Path, out: &Path, blue: Option<bool>) -> Result<()> {
    ensure!(
        !out.exists(),
        "output already exists, choose a new directory"
    );
    let input = input.canonicalize()?;
    let dir = input.parent().context("missing bot folder")?;
    let mut cfg = Ini::new();
    let project = match input
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "cfg" => {
            cfg = ini(&input)?;
            relative(
                dir,
                cfg.get("bot parameters.sb3file")
                    .context("missing sb3file")?,
            )?
        }
        "sb3" => {
            for f in fs::read_dir(dir)? {
                let p = f?.path();
                if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("cfg"))
                    && p.is_file()
                    && !p.is_symlink()
                {
                    let c = ini(&p)?;
                    if c.get("bot parameters.sb3file")
                        .and_then(|s| relative(dir, s).ok())
                        .as_ref()
                        == Some(&input)
                    {
                        ensure!(cfg.is_empty(), "multiple configs, specify a .cfg");
                        cfg = c
                    }
                }
            }
            input.clone()
        }
        _ => bail!("expected a .cfg or .sb3"),
    };
    if let Some(v) = cfg.get("bot parameters.separate_browsers") {
        ensure!(
            matches!(v.to_lowercase().as_str(), "true" | "1" | "yes" | "on"),
            "shared-browser control is unsupported"
        )
    }
    let blue = match (blue, cfg.get("bot parameters.pretend_blue_team")) {
        (Some(b), _) => b,
        (None, Some(v)) => match v.to_lowercase().as_str() {
            "true" | "yes" | "1" | "on" => true,
            "false" | "no" | "0" | "off" => false,
            _ => bail!("invalid pretend_blue_team"),
        },
        _ => {
            eprintln!("No team setting found. Using v4 default false.");
            false
        }
    };
    let name = cfg
        .get("locations.name")
        .map(String::as_str)
        .unwrap_or_else(|| project.file_stem().unwrap().to_str().unwrap_or("Scratch"));
    let (sb3, mut report) = migrate(&fs::read(&project)?, blue)?;
    let looks = cfg
        .get("locations.looks_config")
        .filter(|s| !s.is_empty())
        .map(|s| loadout(&relative(dir, s)?))
        .transpose()?;
    report["name"] = json!(name);
    let config = agent(name, &cfg, looks.is_some());
    fs::create_dir(out)?;
    fs::write(out.join("project.sb3"), sb3)?;
    fs::write(out.join("bot.toml"), config)?;
    if let Some(text) = looks {
        fs::write(out.join("loadout.toml"), text)?
    }
    println!("{report}");
    Ok(())
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let usage =
        "scratch-migrate INPUT.cfg|INPUT.sb3 NEW_DIRECTORY [--pretend-blue | --actual-team]";
    let Some(input) = args.next() else {
        println!("{usage}");
        return Ok(());
    };
    if input == "--help" || input == "-h" {
        println!("{usage}");
        return Ok(());
    }
    let out = args.next().context(usage)?;
    let mut team = None;
    for opt in args {
        match opt.to_str() {
            Some("--pretend-blue" | "--actual-team") => {
                ensure!(team.is_none(), "choose one team option");
                team = Some(opt == "--pretend-blue")
            }
            _ => bail!("{usage}"),
        }
    }
    run(Path::new(&input), Path::new(&out), team)
}
