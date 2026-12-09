//! When each program was last opened: Explorer's `UserAssist` counters.
//!
//! Windows records every program and shortcut started from Explorer, the Start menu
//! or the taskbar under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{GUID}\Count`.
//! The value names are ROT13 of the target (an exe path whose first folder may be a
//! known-folder GUID, a `.lnk` path, or a Store app id `family!App`), and the data
//! (72 bytes since Windows 7) holds the run count at offset 4 and the last run as a
//! `FILETIME` at offset 60. Only the user's own key is read, nothing is written.
//! When the user turned off "Let Windows track app launches" the key is empty and
//! every program stays "unknown", never "unused".
//!
//! Programs started some other way (a command line, another launcher, auto-start)
//! are not counted, so the UI says "no launch recorded", not "never used".

use std::path::Path;

use nfd_platform::registry::{Hive, Value};

use crate::inventory::{Program, within};
use crate::names;
use crate::registry::Registry;

/// Where Explorer keeps the counters (one subkey per kind of target).
pub const USER_ASSIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";

/// Seconds between 1601-01-01 (`FILETIME`) and 1970-01-01.
const EPOCH_DIFF: i64 = 11_644_473_600;

/// One counted target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Decoded target, known-folder GUID replaced by its path when known.
    pub target: String,
    pub count: u32,
    /// Last run, Unix seconds.
    pub last: i64,
}

/// ROT13 of ASCII letters (how `UserAssist` hides its value names).
#[must_use]
pub fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => char::from((c as u8 - b'a' + 13) % 26 + b'a'),
            'A'..='Z' => char::from((c as u8 - b'A' + 13) % 26 + b'A'),
            _ => c,
        })
        .collect()
}

/// `(run count, last run in Unix seconds)` of a Windows 7+ counter; `None` for the
/// older 16-byte format, a counter that never ran, or a time before 1970.
#[must_use]
pub fn parse_counter(data: &[u8]) -> Option<(u32, i64)> {
    let count = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
    let ft = u64::from_le_bytes(data.get(60..68)?.try_into().ok()?);
    if ft == 0 {
        return None;
    }
    let secs = i64::try_from(ft / 10_000_000).ok()? - EPOCH_DIFF;
    (secs > 0).then_some((count, secs))
}

/// The known folders `UserAssist` writes as GUIDs, and the variable naming each.
const KNOWN_FOLDERS: &[(&str, &str, &str)] = &[
    ("{6D809377-6AF0-444B-8957-A3773F02200E}", "ProgramW6432", ""),
    (
        "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}",
        "ProgramFiles(x86)",
        "",
    ),
    ("{905E63B6-C1BF-494E-B29C-65B732D3D21A}", "ProgramFiles", ""),
    ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", "SystemRoot", ""),
    (
        "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}",
        "SystemRoot",
        r"\System32",
    ),
    (
        "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}",
        "SystemRoot",
        r"\SysWOW64",
    ),
    ("{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}", "LOCALAPPDATA", ""),
    ("{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}", "APPDATA", ""),
    ("{5E6C858F-0E22-4760-9AFE-EA3317B67173}", "USERPROFILE", ""),
];

/// `target` with a leading known-folder GUID replaced by its folder.
#[must_use]
pub fn expand_known_folder(target: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
    for (guid, var, sub) in KNOWN_FOLDERS {
        let Some(rest) = target
            .get(..guid.len())
            .filter(|head| head.eq_ignore_ascii_case(guid))
            .map(|_| &target[guid.len()..])
        else {
            continue;
        };
        let base = env(var).or_else(|| {
            (*var == "ProgramW6432")
                .then(|| env("ProgramFiles"))
                .flatten()
        });
        if let Some(base) = base {
            return format!("{}{sub}{rest}", base.trim_end_matches('\\'));
        }
    }
    target.to_owned()
}

/// Every counted target of the current user.
#[must_use]
pub fn launches(reg: &dyn Registry, env: &dyn Fn(&str) -> Option<String>) -> Vec<Launch> {
    let mut out = Vec::new();
    for kind in reg.subkeys(Hive::CurrentUser, USER_ASSIST) {
        let path = format!(r"{USER_ASSIST}\{kind}\Count");
        for (name, value) in reg.values(Hive::CurrentUser, &path).unwrap_or_default() {
            let Value::Binary(data) = value else {
                continue;
            };
            let Some((count, last)) = parse_counter(&data) else {
                continue;
            };
            out.push(Launch {
                target: expand_known_folder(&rot13(&name), env),
                count,
                last,
            });
        }
    }
    out
}

/// The file name of a target without its extension, lower case (`…\Zalo.lnk` →
/// `zalo`), and the extension.
fn stem_ext(target: &str) -> Option<(String, String)> {
    let name = target.rsplit(['\\', '/']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    Some((stem.to_lowercase(), ext.to_lowercase()))
}

/// Fill [`Program::last_used`] from `launches`: an exe inside a program's install
/// folder (the deepest folder wins) or equal to its icon file, a shortcut named
/// like the program, a Store app by its package family. The newest run counts.
pub fn apply(programs: &mut [Program], launches: &[Launch]) {
    for launch in launches {
        let target = launch.target.as_str();
        let mut best: Option<(usize, usize)> = None; // (program index, match strength)
        if let Some((family, _)) = target.split_once('!') {
            if let Some(i) = programs.iter().position(|p| {
                p.package
                    .as_ref()
                    .is_some_and(|pkg| pkg.family.eq_ignore_ascii_case(family))
            }) {
                best = Some((i, usize::MAX));
            }
        } else if let Some((stem, ext)) = stem_ext(target) {
            if ext == "exe" {
                let exe = Path::new(target);
                for (i, p) in programs.iter().enumerate() {
                    let strength = p
                        .install_location
                        .as_deref()
                        .filter(|l| l.components().count() > 2 && within(exe, l))
                        .map(|l| l.as_os_str().len())
                        .or_else(|| {
                            p.icon
                                .as_deref()
                                .is_some_and(|icon| crate::inventory::same(icon, exe))
                                .then_some(1)
                        });
                    if let Some(s) = strength {
                        if best.is_none_or(|(_, b)| s > b) {
                            best = Some((i, s));
                        }
                    }
                }
            } else if ext == "lnk" {
                let key = names::compact(&stem);
                if key.len() >= 3 && !names::GENERIC.contains(&stem.as_str()) {
                    best = programs
                        .iter()
                        .position(|p| names::compact(&p.name) == key)
                        .map(|i| (i, 0));
                }
            }
        }
        if let Some((i, _)) = best {
            let p = &mut programs[i];
            p.last_used = Some(p.last_used.map_or(launch.last, |l| l.max(launch.last)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::Package;
    use crate::{Scope, Source};
    use std::path::PathBuf;

    fn counter(count: u32, unix: i64) -> Vec<u8> {
        let mut d = vec![0u8; 72];
        d[4..8].copy_from_slice(&count.to_le_bytes());
        let ft = u64::try_from((unix + EPOCH_DIFF) * 10_000_000).expect("ft");
        d[60..68].copy_from_slice(&ft.to_le_bytes());
        d
    }

    fn program(name: &str, location: Option<&str>) -> Program {
        Program {
            id: format!("hkcu:{name}"),
            name: name.into(),
            publisher: None,
            version: None,
            source: Source::Win32,
            scope: Scope::User,
            arch: None,
            install_location: location.map(PathBuf::from),
            uninstall: None,
            quiet_uninstall: None,
            icon: None,
            icon_index: 0,
            logo: None,
            installed_at: None,
            last_used: None,
            size: 0,
            size_measured: false,
            product_code: None,
            key: None,
            package: None,
            url: None,
            caution: None,
            blocked: None,
            broken: false,
        }
    }

    #[test]
    fn rot13_round_trips_and_keeps_other_characters() {
        assert_eq!(rot13(r"P:\Hfref\k\Mnyb.rkr"), r"C:\Users\x\Zalo.exe");
        assert_eq!(rot13(&rot13("{6D80}-Ąb_1")), "{6D80}-Ąb_1");
    }

    #[test]
    fn counters_need_the_long_format_and_a_run() {
        assert_eq!(
            parse_counter(&counter(3, 1_700_000_000)),
            Some((3, 1_700_000_000))
        );
        assert_eq!(parse_counter(&[0u8; 16]), None);
        assert_eq!(parse_counter(&[0u8; 72]), None);
    }

    #[test]
    fn known_folder_guids_become_paths() {
        let env = |v: &str| match v {
            "ProgramFiles" => Some(r"C:\Program Files".to_owned()),
            "SystemRoot" => Some(r"C:\Windows".to_owned()),
            _ => None,
        };
        assert_eq!(
            expand_known_folder(
                r"{6D809377-6AF0-444B-8957-A3773F02200E}\Acme\acme.exe",
                &env
            ),
            r"C:\Program Files\Acme\acme.exe"
        );
        assert_eq!(
            expand_known_folder(r"{1ac14e77-02e7-4e5d-b744-2eb1ae5198b7}\notepad.exe", &env),
            r"C:\Windows\System32\notepad.exe"
        );
        assert_eq!(
            expand_known_folder("Microsoft.Foo_8wekyb3d8bbwe!App", &env),
            "Microsoft.Foo_8wekyb3d8bbwe!App"
        );
    }

    #[test]
    fn launches_are_tied_to_programs() {
        let mut list = vec![
            program("Zalo", Some(r"C:\Users\x\AppData\Local\Programs\Zalo")),
            program("Acme Studio", Some(r"C:\Program Files\Acme")),
            program("Acme Studio Tools", Some(r"C:\Program Files\Acme\Tools")),
            program("Paint Pro 2", None),
            program("Never Opened", Some(r"C:\Program Files\Never")),
            program("Store App", None),
        ];
        list[5].source = Source::Store;
        list[5].package = Some(Package {
            full_name: "Contoso.App_1.0_x64__abc".into(),
            family: "Contoso.App_abc".into(),
        });
        let launches = [
            Launch {
                target: r"C:\Users\x\AppData\Local\Programs\Zalo\Zalo-26.11.12\Zalo.exe".into(),
                count: 9,
                last: 300,
            },
            Launch {
                target: r"C:\Users\x\AppData\Local\Programs\Zalo\Zalo.exe".into(),
                count: 2,
                last: 200,
            },
            Launch {
                target: r"C:\Program Files\Acme\Tools\tool.exe".into(),
                count: 1,
                last: 50,
            },
            Launch {
                target: r"C:\Program Files\Acme\acme.exe".into(),
                count: 1,
                last: 40,
            },
            Launch {
                target: r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Paint Pro 2.lnk"
                    .into(),
                count: 1,
                last: 70,
            },
            Launch {
                target: "contoso.app_abc!App".into(),
                count: 1,
                last: 80,
            },
            Launch {
                target: r"C:\Windows\System32\cmd.exe".into(),
                count: 1,
                last: 99,
            },
        ];
        apply(&mut list, &launches);
        let last: Vec<Option<i64>> = list.iter().map(|p| p.last_used).collect();
        assert_eq!(
            last,
            [Some(300), Some(40), Some(50), Some(70), None, Some(80)]
        );
    }
}
