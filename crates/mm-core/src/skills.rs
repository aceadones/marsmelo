//! Skill files: `<data_dir>/skills/<name>/SKILL.md`, like Claude Agent Skills.
//! A small front matter (name, description, apps, triggers) and a markdown body
//! of instructions. The two most relevant to a task go into the system prompt.

use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

const MAX_BODY_IN_PROMPT: usize = 2000;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct SkillFile {
    /// Folder name (a slug); what commands refer to.
    pub name: String,
    pub description: String,
    pub apps: Vec<String>,
    pub triggers: Vec<String>,
    pub body: String,
    /// The whole SKILL.md, for the editor.
    pub content: String,
}

pub fn skills_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("skills")
}

/// "Write an email!" -> "write-an-email". Never empty, never a path.
pub fn slug(name: &str) -> Result<String> {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_alphanumeric() || c == '_' {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        bail!("give the skill a name");
    }
    if out.len() > 60 {
        bail!("skill name is too long (60 characters at most)");
    }
    Ok(out)
}

fn parse_list(v: &str) -> Vec<String> {
    v.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Parse a SKILL.md. `fallback_name` is used when the front matter has no name.
pub fn parse(content: &str, fallback_name: &str) -> Result<SkillFile> {
    let text = content.replace("\r\n", "\n");
    let (mut name, mut description, mut apps, mut triggers) = (String::new(), String::new(), vec![], vec![]);
    let mut body = text.trim().to_string();
    if let Some(rest) = text.trim_start().strip_prefix("---\n") {
        let (front, after) = if let Some(b) = rest.strip_prefix("---") {
            ("", b)
        } else {
            let Some(end) = rest.find("\n---") else { bail!("front matter is not closed with ---") };
            (&rest[..end], &rest[end + 4..])
        };
        for line in front.lines() {
            let Some((k, v)) = line.split_once(':') else { continue };
            let v = v.trim();
            match k.trim().to_lowercase().as_str() {
                "name" => name = v.trim_matches(|c| c == '"' || c == '\'').to_string(),
                "description" => description = v.trim_matches(|c| c == '"' || c == '\'').to_string(),
                "apps" => apps = parse_list(v),
                "triggers" => triggers = parse_list(v),
                _ => {}
            }
        }
        body = after.trim().to_string();
    }
    if name.is_empty() {
        name = fallback_name.to_string();
    }
    let name = slug(&name)?;
    if description.is_empty() {
        description = body.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim_start_matches('#').trim().chars().take(140).collect();
    }
    Ok(SkillFile { name, description, apps, triggers, body, content: content.to_string() })
}

/// All valid skill files, sorted by name. Broken ones are skipped.
pub fn list(dir: &Path) -> Vec<SkillFile> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let folder = e.file_name().to_string_lossy().to_string();
        let Ok(content) = std::fs::read_to_string(e.path().join("SKILL.md")) else { continue };
        if let Ok(mut s) = parse(&content, &folder) {
            s.name = folder; // the folder is the identity
            out.push(s);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Save (create or replace) `<dir>/<slug(name)>/SKILL.md`.
pub fn save(dir: &Path, name: &str, content: &str) -> Result<SkillFile> {
    let folder = slug(name)?;
    let mut s = parse(content, &folder)?;
    if content.trim().is_empty() || s.body.is_empty() {
        bail!("the skill has no instructions");
    }
    let path = dir.join(&folder);
    std::fs::create_dir_all(&path)?;
    std::fs::write(path.join("SKILL.md"), content)?;
    s.name = folder;
    Ok(s)
}

pub fn delete(dir: &Path, name: &str) -> Result<()> {
    let folder = slug(name)?;
    let path = dir.join(&folder);
    if !path.join("SKILL.md").exists() {
        bail!("no skill named {folder}");
    }
    std::fs::remove_dir_all(path)?;
    Ok(())
}

fn copy_dir(from: &Path, to: &Path, depth: u32) -> Result<()> {
    if depth > 4 {
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let ft = e.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        let dest = to.join(e.file_name());
        if ft.is_dir() {
            copy_dir(&e.path(), &dest, depth + 1)?;
        } else if e.metadata()?.len() <= 1_000_000 {
            std::fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}

/// Import a skill folder (with a SKILL.md) or a single .md file.
pub fn import(dir: &Path, path: &Path) -> Result<SkillFile> {
    let path = path.canonicalize().map_err(|_| anyhow!("{} does not exist", path.display()))?;
    if path.is_dir() {
        let content = std::fs::read_to_string(path.join("SKILL.md")).map_err(|_| anyhow!("that folder has no SKILL.md"))?;
        let fallback = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let s = parse(&content, &fallback)?;
        let dest = dir.join(&s.name);
        if dest != path {
            copy_dir(&path, &dest, 0)?;
        }
        return Ok(SkillFile { name: s.name.clone(), ..s });
    }
    if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("md")) != Some(true) {
        bail!("pick a skill folder or a .md file");
    }
    let content = std::fs::read_to_string(&path)?;
    let stem = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = if stem.eq_ignore_ascii_case("skill") { path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or(stem) } else { stem };
    let s = parse(&content, &stem)?;
    save(dir, &s.name, &content)
}

/// Turn a learned routine into a skill file the person can edit and share.
pub fn export_routine(dir: &Path, name: &str, trigger: &str, steps: &[String]) -> Result<SkillFile> {
    let title = slug(name)?;
    let desc: String = trigger.chars().take(140).collect::<String>().replace('\n', " ");
    let mut c = format!("---\nname: {title}\ndescription: {desc}\ntriggers: [{}]\n---\n# {name}\n\nSteps that worked before (ids change, so match by label):\n\n", trigger.replace([',', '\n'], " "));
    for (i, s) in steps.iter().enumerate() {
        c.push_str(&format!("{}. {s}\n", i + 1));
    }
    save(dir, &title, &c)
}

/// Three starter skills, written once when the folder is missing or empty.
pub fn seed_examples(dir: &Path) {
    if std::fs::read_dir(dir).map(|mut r| r.next().is_some()).unwrap_or(false) {
        return;
    }
    let examples = [
        ("mail-write-and-send", "---\nname: mail-write-and-send\ndescription: Write an email in Mail and send it\napps: [Mail]\ntriggers: [email, mail, send a message to, write to]\n---\n# Write and send an email\n\n1. open_app Mail, then press New Message.\n2. set_text the To field, then Subject, then the message body.\n3. Re-read the draft on screen: the right person, the right subject, no placeholder text.\n4. Press Send only when the task asked to send. Sending pauses for the person to confirm.\n"),
        ("safari-open-and-search", "---\nname: safari-open-and-search\ndescription: Open a website in Safari or search the web\napps: [Safari]\ntriggers: [website, search, google, look up, open site, browse]\n---\n# Open a site and search\n\n1. open_url for a known address; otherwise open_app Safari and set_text the address bar.\n2. To search, type the query into the address bar and press Return.\n3. Wait for the new screen before pressing results; ids change after every page load.\n4. Read the page text from the screen list and answer with say, then done.\n"),
        ("notes-create-a-note", "---\nname: notes-create-a-note\ndescription: Create a new note in Notes with a title and text\napps: [Notes]\ntriggers: [note, notes, jot down, write down, remember this]\n---\n# Create a note\n\n1. open_app Notes, then press the New Note button.\n2. set_text the first line (it becomes the title), then the rest of the text.\n3. Check the note shows the text, then call done.\n"),
    ];
    for (name, content) in examples {
        let _ = save(dir, name, content);
    }
}

const STOP: &[&str] = &["the", "and", "for", "with", "that", "this", "from", "into", "then", "your", "you", "are", "have", "please", "can", "will", "all", "its", "out", "about"];

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).map(|w| w.to_lowercase()).filter(|w| w.len() >= 3 && !STOP.contains(&w.as_str())).collect()
}

fn score(s: &SkillFile, task: &str, task_words: &[String], front_app: Option<&str>) -> usize {
    let lower = task.to_lowercase();
    let mut pool = words(&s.name.replace('-', " "));
    pool.extend(words(&s.description));
    for t in &s.triggers {
        pool.extend(words(t));
    }
    pool.sort();
    pool.dedup();
    let mut n = task_words.iter().filter(|w| pool.contains(w)).count();
    for t in &s.triggers {
        if t.len() >= 3 && lower.contains(&t.to_lowercase()) {
            n += 2;
        }
    }
    for a in &s.apps {
        let a = a.to_lowercase();
        if front_app.map(|f| f.to_lowercase() == a).unwrap_or(false) {
            n += 2;
        }
        if lower.contains(&a) {
            n += 2;
        }
    }
    n
}

/// The `limit` most relevant skills for a task (score 2+ only), best first.
pub fn pick<'a>(skills: &'a [SkillFile], task: &str, front_app: Option<&str>, limit: usize) -> Vec<&'a SkillFile> {
    let tw = words(task);
    let mut scored: Vec<(usize, &SkillFile)> = skills.iter().map(|s| (score(s, task, &tw, front_app), s)).filter(|(n, _)| *n >= 2).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.cmp(&b.1.name)));
    scored.into_iter().take(limit).map(|(_, s)| s).collect()
}

/// The text injected into the prompt for one skill.
pub fn prompt_text(s: &SkillFile) -> String {
    let body: String = s.body.chars().take(MAX_BODY_IN_PROMPT).collect();
    format!("### {} — {}\n{}\n", s.name, s.description, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("mm-skills-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parses_front_matter_and_body() {
        let s = parse("---\nname: My Skill\ndescription: \"Does things\"\napps: [Mail, \"Safari\"]\ntriggers: [a b, c]\n---\n# Hi\nstep 1\n", "x").unwrap();
        assert_eq!(s.name, "my-skill");
        assert_eq!(s.description, "Does things");
        assert_eq!(s.apps, vec!["Mail", "Safari"]);
        assert_eq!(s.triggers, vec!["a b", "c"]);
        assert!(s.body.starts_with("# Hi"));
        // No front matter: name from the fallback, description from the first line.
        let p = parse("# Plain\nbody", "plain-one").unwrap();
        assert_eq!((p.name.as_str(), p.description.as_str()), ("plain-one", "Plain"));
        assert!(parse("---\nname: x\nno end", "x").is_err());
    }

    #[test]
    fn save_list_delete_and_names_cannot_escape() {
        let d = tmp();
        save(&d, "My Skill", "---\ndescription: d\n---\nbody").unwrap();
        assert!(d.join("my-skill/SKILL.md").exists());
        assert_eq!(list(&d).len(), 1);
        assert!(save(&d, "../evil", "---\n---\nbody").unwrap().name == "evil");
        assert!(!d.parent().unwrap().join("evil").exists());
        assert!(save(&d, "  ", "body").is_err());
        assert!(save(&d, "empty", "---\nname: empty\n---\n").is_err());
        delete(&d, "my-skill").unwrap();
        assert!(delete(&d, "my-skill").is_err());
        assert_eq!(list(&d).len(), 1);
    }

    #[test]
    fn imports_a_folder_and_a_markdown_file() {
        let d = tmp();
        let src = tmp();
        std::fs::create_dir_all(src.join("pack/refs")).unwrap();
        std::fs::write(src.join("pack/SKILL.md"), "---\nname: packed\ndescription: p\n---\nbody").unwrap();
        std::fs::write(src.join("pack/refs/a.txt"), "x").unwrap();
        assert_eq!(import(&d, &src.join("pack")).unwrap().name, "packed");
        assert!(d.join("packed/refs/a.txt").exists());
        std::fs::write(src.join("solo.md"), "# Solo\nbody").unwrap();
        assert_eq!(import(&d, &src.join("solo.md")).unwrap().name, "solo");
        std::fs::write(src.join("x.txt"), "no").unwrap();
        assert!(import(&d, &src.join("x.txt")).is_err());
        assert!(import(&d, &src.join("missing")).is_err());
    }

    #[test]
    fn seeds_only_into_an_empty_folder_and_picks_the_right_two() {
        let d = tmp().join("skills");
        seed_examples(&d);
        let all = list(&d);
        assert_eq!(all.len(), 3);
        delete(&d, "notes-create-a-note").unwrap();
        seed_examples(&d);
        assert_eq!(list(&d).len(), 2, "not re-seeded once the person has changed the folder");
        let all = list(&d);
        let p = pick(&all, "write an email to Sam and send it", None, 2);
        assert_eq!(p[0].name, "mail-write-and-send");
        // The front app alone is enough to surface a skill; nothing relevant gives nothing.
        let p = pick(&all, "do the thing", Some("Safari"), 2);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "safari-open-and-search");
        assert!(pick(&all, "zzz qqq", Some("Finder"), 2).is_empty());
        assert!(pick(&all, "email search the web via Safari and Mail", None, 2).len() == 2);
    }

    #[test]
    fn a_routine_exports_as_a_skill_file() {
        let d = tmp();
        let s = export_routine(&d, "Click New Message", "click new message, then type", &["press New Message".into(), "type hello".into()]).unwrap();
        assert_eq!(s.name, "click-new-message");
        assert!(s.body.contains("1. press New Message"));
        assert_eq!(list(&d).len(), 1);
    }
}
