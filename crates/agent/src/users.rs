use anyhow::{Context, Result};
use common::models::LocalUser;
use std::collections::HashMap;

const SKIP_SHELLS: &[&str] = &["/usr/sbin/nologin", "/bin/nologin", "/bin/false", "/sbin/nologin"];

/// Parse /etc/passwd and return all real local users.
pub fn scan_local_users(min_uid: u32) -> Result<Vec<LocalUser>> {
    let content = std::fs::read_to_string("/etc/passwd")?;
    let mut users = parse_passwd(&content, min_uid);
    // Only root can read the sudoers files; elsewhere (tests, dev runs) leave it unknown.
    if let Ok(groups) = std::fs::read_to_string("/etc/group") {
        let sudoers = read_sudoers();
        let primary = parse_primary_gids(&content);
        for u in &mut users {
            u.can_admin = sudoers
                .as_deref()
                .map(|s| can_admin(&u.username, primary.get(&u.username).copied(), &groups, s));
        }
    }
    Ok(users)
}

/// Groups whose members may administer the system on common distributions.
const ADMIN_GROUPS: &[&str] = &["wheel", "sudo", "admin"];

/// `/etc/sudoers` plus `/etc/sudoers.d/*` (skipping names sudo itself ignores:
/// with a `.` or ending in `~`). `None` if the main file is unreadable.
fn read_sudoers() -> Option<String> {
    let mut all = std::fs::read_to_string("/etc/sudoers").ok()?;
    if let Ok(rd) = std::fs::read_dir("/etc/sudoers.d") {
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files {
            let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.contains('.') || name.ends_with('~') {
                continue;
            }
            if let Ok(t) = std::fs::read_to_string(&f) {
                all.push('\n');
                all.push_str(&t);
            }
        }
    }
    Some(all)
}

fn parse_primary_gids(passwd: &str) -> HashMap<String, u32> {
    passwd
        .lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split(':').collect();
            Some((p.first()?.to_string(), p.get(3)?.parse().ok()?))
        })
        .collect()
}

/// Members of a group by name (supplementary members, plus users whose primary gid it is).
fn in_group(user: &str, primary_gid: Option<u32>, group_file: &str, group: &str) -> bool {
    group_file.lines().any(|l| {
        let p: Vec<&str> = l.split(':').collect();
        p.len() >= 4
            && p[0] == group
            && (p[3].split(',').any(|m| m.trim() == user) || p[2].parse::<u32>().ok().is_some_and(|g| Some(g) == primary_gid))
    })
}

/// Can `user` become administrator: in an admin group, or named — directly or
/// through `%group` — by a sudoers rule. Any rule counts (it runs something as root).
fn can_admin(user: &str, primary_gid: Option<u32>, group_file: &str, sudoers: &str) -> bool {
    if ADMIN_GROUPS.iter().any(|g| in_group(user, primary_gid, group_file, g)) {
        return true;
    }
    sudoers.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('@')).any(|l| {
        let who = l.split_whitespace().next().unwrap_or("");
        if who == "Defaults" || who.starts_with("Defaults") {
            return false;
        }
        who == user || who.strip_prefix('%').is_some_and(|g| in_group(user, primary_gid, group_file, g))
    })
}

fn parse_passwd(content: &str, min_uid: u32) -> Vec<LocalUser> {
    let mut users = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // username:password:uid:gid:gecos:home:shell
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 7 {
            continue;
        }
        let username = parts[0];
        let uid: u32 = match parts[2].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let gecos = parts[4]; // display name (GECOS field, first comma-delimited value)
        let shell = parts[6];

        if uid < min_uid {
            continue;
        }
        if username == "nobody" {
            continue;
        }
        if SKIP_SHELLS.contains(&shell) {
            continue;
        }

        let display_name = gecos.split(',').next().unwrap_or(username).trim();
        let display_name = if display_name.is_empty() {
            username.to_string()
        } else {
            display_name.to_string()
        };

        users.push(LocalUser {
            local_uid: uid,
            username: username.to_string(),
            display_name, can_admin: None
        });
    }
    users
}

/// `/etc/passwd` users, then the logged-in ones (sssd/AD…) not already among
/// them. A failed logged-in scan only logs a warning: the local list still goes out.
pub fn scan_users(min_uid: u32) -> Result<Vec<LocalUser>> {
    let mut users = scan_local_users(min_uid)?;
    match scan_logged_in_users(min_uid) {
        Ok(more) => join_users(&mut users, more),
        Err(e) => tracing::warn!("logged-in user scan failed: {e:#}"),
    }
    Ok(users)
}

/// Appends the users of `more` whose uid isn't in `users` yet, so an entry
/// from `/etc/passwd` (which knows `can_admin`) wins over a logged-in one.
fn join_users(users: &mut Vec<LocalUser>, more: Vec<LocalUser>) {
    for u in more {
        if !users.iter().any(|k| k.local_uid == u.local_uid) {
            users.push(u);
        }
    }
}

/// The login records file that `who` reads.
const UTMP_PATH: &str = "/run/utmp";
/// glibc `struct utmp` on Linux x86_64 and aarch64: 384 bytes, `ut_type` (i16)
/// at offset 0, `ut_user` (32 bytes, NUL-padded) at offset 44.
const UTMP_RECORD_SIZE: usize = 384;
const UT_USER_OFFSET: usize = 44;
const UT_NAMESIZE: usize = 32;
/// `ut_type` of a normal user login.
const USER_PROCESS: i16 = 7;

/// Logged-in users, local or from the directory (sssd/AD/LDAP): the equivalent
/// of `who` for the usernames, then `getent passwd <username>` for each one.
/// Same filters as [`scan_local_users`]; each user appears once however many
/// sessions they have. `can_admin` stays unknown (local group files don't
/// describe directory users).
pub fn scan_logged_in_users(min_uid: u32) -> Result<Vec<LocalUser>> {
    let names = logged_in_usernames()?;
    Ok(users_from_names(&names, min_uid, getent_passwd))
}

/// Usernames from `/run/utmp`, in login order without duplicates. A missing
/// file (no one logged in yet, or a system without utmp) gives an empty list.
fn logged_in_usernames() -> Result<Vec<String>> {
    match std::fs::read(UTMP_PATH) {
        Ok(data) => Ok(parse_utmp_usernames(&data)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("reading {UTMP_PATH}")),
    }
}

fn parse_utmp_usernames(data: &[u8]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for rec in data.as_chunks::<UTMP_RECORD_SIZE>().0 {
        if i16::from_ne_bytes([rec[0], rec[1]]) != USER_PROCESS {
            continue;
        }
        let field = &rec[UT_USER_OFFSET..UT_USER_OFFSET + UT_NAMESIZE];
        let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
        let Ok(name) = std::str::from_utf8(&field[..end]) else { continue };
        if valid_username(name) && !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    }
    names
}

/// Safe to pass to `getent`: not an option (`-x`), not all digits (getent would
/// treat it as a uid), and nothing that can't be in a passwd name field.
fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.bytes().all(|b| b.is_ascii_digit())
        && !name.chars().any(|c| c == ':' || c.is_whitespace() || c.is_control())
}

/// The passwd line for `name` through NSS (`getent passwd <name>`), so sssd and
/// other directory sources are included even from the static musl binary.
/// `None` if the user isn't found or `getent` can't run.
fn getent_passwd(name: &str) -> Option<String> {
    let out = std::process::Command::new("getent").args(["passwd", name]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()?.lines().next().map(str::to_string)
}

/// Looks up each name and keeps the entries that pass the passwd filters,
/// matching the name asked for, one per uid.
fn users_from_names(names: &[String], min_uid: u32, lookup: impl Fn(&str) -> Option<String>) -> Vec<LocalUser> {
    let mut users: Vec<LocalUser> = Vec::new();
    for name in names {
        let Some(line) = lookup(name) else { continue };
        for u in parse_passwd(&line, min_uid) {
            if u.username == *name && !users.iter().any(|k| k.local_uid == u.local_uid) {
                users.push(u);
            }
        }
    }
    users
}

/// Home directories by uid, from `/etc/passwd`.
pub fn home_dirs() -> HashMap<u32, std::path::PathBuf> {
    std::fs::read_to_string("/etc/passwd").map(|c| parse_home_dirs(&c)).unwrap_or_default()
}

fn parse_home_dirs(content: &str) -> HashMap<u32, std::path::PathBuf> {
    content
        .lines()
        .filter_map(|l| {
            let parts: Vec<&str> = l.trim().split(':').collect();
            (parts.len() >= 7).then(|| Some((parts[2].parse().ok()?, parts[5].into()))).flatten()
        })
        .collect()
}

/// Computes the diff between a previous user snapshot and the current scan.
/// Returns (current_list, added, removed_uids).
pub fn diff_users(
    previous: &HashMap<u32, LocalUser>,
    current: &[LocalUser],
) -> (Vec<LocalUser>, Vec<u32>) {
    let current_map: HashMap<u32, &LocalUser> =
        current.iter().map(|u| (u.local_uid, u)).collect();

    // new accounts, and accounts whose admin rights changed (removed from wheel…)
    let added: Vec<LocalUser> = current
        .iter()
        .filter(|u| previous.get(&u.local_uid).is_none_or(|p| p.can_admin != u.can_admin))
        .cloned()
        .collect();

    let removed_uids: Vec<u32> = previous
        .keys()
        .filter(|uid| !current_map.contains_key(uid))
        .copied()
        .collect();

    (added, removed_uids)
}

pub fn users_to_map(users: &[LocalUser]) -> HashMap<u32, LocalUser> {
    users.iter().map(|u| (u.local_uid, u.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_admin_rights() {
        let groups = "root:x:0:\nwheel:x:998:adam,dad\nsudo:x:27:\nkids:x:1500:zuzia,jacek\nadmin:x:1600:\nzuzia:x:1001:\nboss:x:1700:\n";
        let sudoers = "Defaults env_reset\n# kid:\n#includedir /etc/sudoers.d\n@includedir /etc/sudoers.d\nroot ALL=(ALL) ALL\n%wheel ALL=(ALL) ALL\njacek ALL=(ALL) NOPASSWD: /usr/bin/pacman\n%kidsadmins ALL=(ALL) ALL\n";
        assert!(can_admin("adam", Some(1000), groups, sudoers)); // wheel member
        assert!(can_admin("jacek", Some(1002), groups, sudoers)); // own sudoers rule
        assert!(!can_admin("zuzia", Some(1001), groups, sudoers)); // just "kids"
        assert!(can_admin("boss", Some(1600), groups, sudoers)); // primary group is admin
        assert!(!can_admin("kid", Some(1003), groups, sudoers)); // only in a comment
        let with_group_rule = format!("{sudoers}%kids ALL=(ALL) ALL\n");
        assert!(can_admin("zuzia", Some(1001), groups, &with_group_rule));
    }

    #[test]
    fn admin_change_resends_the_user() {
        let u = |admin| LocalUser { local_uid: 1001, username: "zuzia".into(), display_name: "Zuzia".into(), can_admin: admin };
        let prev = users_to_map(&[u(Some(true))]);
        assert_eq!(diff_users(&prev, &[u(Some(true))]).0.len(), 0);
        assert_eq!(diff_users(&prev, &[u(Some(false))]).0.len(), 1);
    }

    fn utmp_record(ut_type: i16, user: &str) -> Vec<u8> {
        let mut rec = vec![0u8; UTMP_RECORD_SIZE];
        rec[..2].copy_from_slice(&ut_type.to_ne_bytes());
        rec[UT_USER_OFFSET..UT_USER_OFFSET + user.len()].copy_from_slice(user.as_bytes());
        rec
    }

    #[test]
    fn utmp_gives_logged_in_usernames_once() {
        let data = [
            utmp_record(2, "reboot"),       // BOOT_TIME
            utmp_record(7, "maxk"),         // seat0
            utmp_record(7, "maxk"),         // tty5, same user
            utmp_record(8, "gone"),         // DEAD_PROCESS
            utmp_record(7, "kid@ad.local"), // sssd fully-qualified name
            utmp_record(7, "-rf"),          // would be a getent option
            utmp_record(7, "1000"),         // getent would read it as a uid
        ]
        .concat();
        assert_eq!(parse_utmp_usernames(&data), ["maxk", "kid@ad.local"]);
        // a trailing partial record is ignored
        assert_eq!(parse_utmp_usernames(&data[..UTMP_RECORD_SIZE * 2 + 10]), ["maxk"]);
    }

    #[test]
    fn logged_in_users_come_from_the_lookup() {
        let lookup = |name: &str| match name {
            "maxk" => Some("maxk:x:1000:1000:Max K:/home/maxk:/bin/bash".to_string()),
            "kid@ad.local" => Some("kid@ad.local:*:133601110:133600513:Kid:/home/kid:/bin/bash".to_string()),
            "svc" => Some("svc:x:990:990::/srv:/bin/bash".to_string()), // below min_uid
            "locked" => Some("locked:x:1002:1002::/home/locked:/sbin/nologin".to_string()),
            "alias" => Some("someone:x:1003:1003::/home/someone:/bin/bash".to_string()), // name mismatch
            _ => None,
        };
        let names: Vec<String> =
            ["maxk", "kid@ad.local", "svc", "locked", "alias", "unknown"].map(String::from).into();
        let users = users_from_names(&names, 1000, lookup);
        let got: Vec<(&str, u32, &str)> =
            users.iter().map(|u| (u.username.as_str(), u.local_uid, u.display_name.as_str())).collect();
        assert_eq!(got, [("maxk", 1000, "Max K"), ("kid@ad.local", 133601110, "Kid")]);
        assert!(users.iter().all(|u| u.can_admin.is_none()));
    }

    #[test]
    fn join_keeps_passwd_entries_and_adds_the_rest() {
        let u = |uid, name: &str, admin| LocalUser {
            local_uid: uid,
            username: name.into(),
            display_name: name.into(),
            can_admin: admin,
        };
        let mut users = vec![u(1000, "maxk", Some(true))];
        join_users(&mut users, vec![u(1000, "maxk", None), u(133601110, "kid@ad.local", None)]);
        let got: Vec<(u32, Option<bool>)> = users.iter().map(|u| (u.local_uid, u.can_admin)).collect();
        assert_eq!(got, [(1000, Some(true)), (133601110, None)]);
    }

    #[test]
    fn parses_home_dirs() {
        let homes = parse_home_dirs("root:x:0:0:root:/root:/bin/bash\nkid:x:1001:1001:Kid:/home/kid:/bin/bash\nbroken\n");
        assert_eq!(homes[&1001], std::path::PathBuf::from("/home/kid"));
        assert_eq!(homes.len(), 2);
    }

    #[test]
    fn parse_passwd_filters_correctly() {
        let content = "\
root:x:0:0:root:/root:/bin/bash
daemon:x:1:1:Daemon:/usr/sbin:/usr/sbin/nologin
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin
tom:x:1000:1000:Tom Smith,,,:/home/tom:/bin/bash
alice:x:1001:1001:Alice:/home/alice:/bin/zsh
svc:x:999:999:Service:/srv:/bin/false
";
        let users = parse_passwd(content, 1000);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].username, "tom");
        assert_eq!(users[0].display_name, "Tom Smith");
        assert_eq!(users[1].username, "alice");
        assert_eq!(users[1].display_name, "Alice");
    }
}
