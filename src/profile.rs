use regex::Regex;
use serde::{Deserialize, Serialize};

/// Perfil que describe cómo partir cada línea del log en columnas.
/// Las columnas se derivan de los grupos nombrados (?P<nombre>...) del regex.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogProfile {
    pub name: String,
    pub pattern: String,
}

#[derive(Debug, Clone)]
pub struct CompiledProfile {
    #[allow(dead_code)]
    pub name: String,
    pub pattern: String,
    pub regex: Regex,
    pub columns: Vec<String>,
}

impl CompiledProfile {
    pub fn level_column(&self) -> Option<usize> {
        self.columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case("level"))
    }
}

pub fn compile_profile(p: &LogProfile) -> Result<CompiledProfile, regex::Error> {
    let regex = Regex::new(&p.pattern)?;
    let mut columns: Vec<String> = regex
        .capture_names()
        .flatten()
        .map(|s| s.to_string())
        .collect();
    if columns.is_empty() {
        // Sin grupos nombrados: una sola columna con el grupo 1 o la línea entera.
        columns.push("value".to_string());
    }
    Ok(CompiledProfile {
        name: p.name.clone(),
        pattern: p.pattern.clone(),
        regex,
        columns,
    })
}

pub fn builtin_profiles() -> Vec<LogProfile> {
    vec![
        LogProfile {
            name: "Genérico (timestamp level msg)".to_string(),
            // El nivel va en un grupo opcional con `\b`: sin él, `WARN` ganaba
            // a `WARNING` y dejaba "ING ..." en el mensaje.
            pattern: r"^(?P<timestamp>\d{4}[-/]\d{2}[-/]\d{2}[ T]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?)?\s*(?:(?P<level>DEBUG|INFO|WARNING|WARN|ERROR|TRACE|FATAL)\b)?\s*(?P<msg>.*)$"
                .to_string(),
        },
        LogProfile {
            name: "log4j (%d [%t] LEVEL logger - msg)".to_string(),
            pattern: r"^(?P<timestamp>\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}[.,]\d+)\s+\[(?P<thread>[^\]]+)\]\s+(?P<level>DEBUG|INFO|WARN|ERROR|TRACE|FATAL)\s+(?P<logger>\S+)\s+-\s+(?P<msg>.*)$".to_string(),
        },
        LogProfile {
            name: "Apache Combined".to_string(),
            // Referer y user-agent opcionales: casa con Combined y con Common.
            pattern: r#"^(?P<host>\S+) \S+ (?P<user>\S+) \[(?P<timestamp>[^\]]+)\] "(?P<request>[^"]*)" (?P<status>\d{3}) (?P<size>\S+)(?: "(?P<referer>[^"]*)" "(?P<agent>[^"]*)")?$"#.to_string(),
        },
        LogProfile {
            name: "Syslog".to_string(),
            pattern: r"^(?P<timestamp>\w{3}\s+\d{1,2} \d{2}:\d{2}:\d{2})\s+(?P<host>\S+)\s+(?P<process>[^:]+):\s*(?P<msg>.*)$".to_string(),
        },
        LogProfile {
            name: "Spring Boot".to_string(),
            pattern: r"^(?P<timestamp>\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}[.,]\d+)\s+(?P<level>TRACE|DEBUG|INFO|WARN|WARNING|ERROR|FATAL)\s+(?P<pid>\d+)\s+---\s+\[(?P<thread>[^\]]+)\]\s+(?P<logger>\S+)\s*:\s*(?P<msg>.*)$".to_string(),
        },
        LogProfile {
            name: "Python logging".to_string(),
            pattern: r"^(?P<timestamp>\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}[.,]\d+)\s+-\s+(?P<logger>\S+)\s+-\s+(?P<level>DEBUG|INFO|WARNING|WARN|ERROR|CRITICAL)\s+-\s+(?P<msg>.*)$".to_string(),
        },
        LogProfile {
            name: "Serilog (.NET)".to_string(),
            pattern: r"^\[(?P<timestamp>[^\]]+?)\s+(?P<level>VRB|DBG|INF|INFO|WRN|WARNING|ERR|ERROR|FTL|FATAL)\]\s*(?P<msg>.*)$".to_string(),
        },
        LogProfile {
            name: "Nginx Access".to_string(),
            pattern: r#"^(?P<host>\S+) - (?P<user>\S+) \[(?P<timestamp>[^\]]+)\] "(?P<request>[^"]*)" (?P<status>\d{3}) (?P<size>\S+)(?: "(?P<referer>[^"]*)" "(?P<agent>[^"]*)")?$"#.to_string(),
        },
        LogProfile {
            name: "Syslog (RFC5424)".to_string(),
            pattern: r"^<(?P<priority>\d+)>(?P<version>\d+)\s+(?P<timestamp>\S+)\s+(?P<host>\S+)\s+(?P<app>\S+)\s+(?P<proc>\S+)\s+(?P<msgid>\S+)\s+(?P<structured>\[.*?\]|-)\s*(?P<msg>.*)$".to_string(),
        },
        LogProfile {
            name: "JSON Pino (level, time, msg)".to_string(),
            pattern: r#"^\s*\{\s*"level"\s*:\s*(?P<level>[^,}]+)\s*,\s*"time"\s*:\s*(?P<timestamp>[^,}]+).*?"msg"\s*:\s*"(?P<msg>(?:[^"\\]|\\.)*)".*\}\s*$"#.to_string(),
        },
        LogProfile {
            name: "logfmt / Loki (ts, level, msg)".to_string(),
            pattern: r#"^(?:ts=(?P<timestamp>\S+)\s+)?level=(?P<level>[A-Za-z]+)\s+msg="(?P<msg>(?:[^"\\]|\\.)*)"(?:\s+(?P<extra>.*))?$"#.to_string(),
        },
        LogProfile {
            name: "Logs UDA".to_string(),
            // `##| fecha ~~ sesión ~~ ip ~~ … ~~ nivel ~~ mensaje ~~ extra |##`.
            // El cierre `~~ extra |##` es opcional: en las entradas de varias
            // líneas la primera no lo lleva.
            pattern: r#"^##\|\s*(?P<timestamp>\d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2}[:.,]\d+)\s*~~\s*(?P<session>[^\s~]*)\s*~~\s*(?P<ip>[^\s~]*)\s*~~\s*(?P<user>[^\s~]*)\s*~~\s*(?P<profile>[^\s~]*)\s*~~\s*(?P<app>[^\s~]*)\s*~~\s*(?P<server>[^\s~]*)\s*~~\s*(?P<subsystem>[^~]*?)\s*~~\s*(?P<thread>[^\s~]*)\s*~~\s*(?P<logger>\S+)\s+~~\s+(?P<level>DEBUG|INFO|WARN|ERROR|TRACE|FATAL)\s+~~\s+(?P<msg>.*?)(?:\s+~~\s*(?P<extra>.*?)\s*\|##)?$"#.to_string(),
        },
        LogProfile {
            name: "Kubernetes CRI (stdout/stderr)".to_string(),
            pattern: r"^(?P<timestamp>\S+)\s+(?P<stream>stdout|stderr)\s+(?P<flag>[FP])\s+(?P<msg>.*)$".to_string(),
        },
    ]
}

#[allow(dead_code)]
pub fn default_profile() -> LogProfile {
    builtin_profiles().remove(0)
}

/// Patrones con bugs que publicaron versiones anteriores de los predefinidos:
/// `(nombre del predefinido, patrón antiguo)`. Quedaron guardados literalmente
/// en profiles.json y en cada favorito, así que al cargar se actualizan.
pub(crate) const LEGACY_BUILTIN_PATTERNS: &[(&str, &str)] = &[
    (
        "Genérico (timestamp level msg)",
        r"^(?P<timestamp>\d{4}[-/]\d{2}[-/]\d{2}[ T]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?)?\s*(?P<level>DEBUG|INFO|WARN|WARNING|ERROR|TRACE|FATAL)?\s*(?P<msg>.*)$",
    ),
    (
        "Apache Combined",
        r#"^(?P<host>\S+) \S+ (?P<user>\S+) \[(?P<timestamp>[^\]]+)\] "(?P<request>[^"]*)" (?P<status>\d{3}) (?P<size>\S+)$"#,
    ),
];

/// Si `pattern` es un patrón predefinido antiguo, devuelve el actual.
/// Los patrones del usuario (cualquier otro texto) no se tocan.
pub fn upgrade_legacy_pattern(pattern: &str) -> Option<String> {
    let (name, _) = LEGACY_BUILTIN_PATTERNS
        .iter()
        .find(|(_, old)| *old == pattern)?;
    builtin_profiles()
        .into_iter()
        .find(|p| p.name == *name)
        .map(|p| p.pattern)
}

// ---------- persistencia (profiles.json) ----------

fn profiles_path() -> Option<std::path::PathBuf> {
    crate::paths::config_file("profiles.json")
}

/// Fusiona los builtins que falten (por nombre) sobre los guardados y
/// actualiza los patrones predefinidos antiguos (ver `upgrade_legacy_pattern`).
/// Así futuras versiones pueden añadir perfiles sin pisar los del usuario.
/// Los predefinidos que el usuario eliminó (`deleted`, por nombre) no se
/// vuelven a añadir. Devuelve `(perfiles, hubo_cambios)`. Función pura.
pub fn merge_profiles(stored: Vec<LogProfile>, deleted: &[String]) -> (Vec<LogProfile>, bool) {
    let mut out = stored;
    let mut changed = false;
    for p in out.iter_mut() {
        if let Some(pattern) = upgrade_legacy_pattern(&p.pattern) {
            p.pattern = pattern;
            changed = true;
        }
    }
    for builtin in builtin_profiles() {
        if !out.iter().any(|p| p.name == builtin.name) && !deleted.contains(&builtin.name) {
            out.push(builtin);
            changed = true;
        }
    }
    if out.is_empty() {
        out = builtin_profiles();
        changed = true;
    }
    (out, changed)
}

/// Carga los perfiles del fichero de configuración. Si no existe, lo crea
/// con los builtins. Si existe pero le faltan builtins nuevos, los añade.
pub fn load_profiles(deleted: &[String]) -> Vec<LogProfile> {
    let Some(path) = profiles_path() else {
        return builtin_profiles();
    };
    let stored: Vec<LogProfile> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_else(builtin_profiles);
    let (merged, changed) = merge_profiles(stored, deleted);
    if changed || !path.is_file() {
        save_profiles(&merged);
    }
    merged
}

pub fn save_profiles(profiles: &[LogProfile]) {
    // Los tests no escriben la configuración real del usuario.
    if cfg!(test) {
        return;
    }
    let Some(path) = profiles_path() else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(profiles) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtins_compile_with_columns() {
        let profiles = builtin_profiles();
        assert!(profiles.len() >= 10, "se esperan al menos 10 perfiles");
        for p in &profiles {
            let c = compile_profile(p)
                .unwrap_or_else(|e| panic!("perfil «{}» no compila: {e}", p.name));
            assert!(!c.columns.is_empty(), "perfil «{}» sin columnas", p.name);
        }
    }

    #[test]
    fn merge_adds_missing_builtins_without_clobbering_user_ones() {
        let stored = vec![LogProfile {
            name: "Mío".to_string(),
            pattern: r"^(?P<msg>.*)$".to_string(),
        }];
        let (merged, changed) = merge_profiles(stored, &[]);
        assert!(changed);
        assert_eq!(merged[0].name, "Mío");
        assert_eq!(merged[0].pattern, r"^(?P<msg>.*)$");
        // Todos los builtins presentes una sola vez.
        for b in builtin_profiles() {
            assert_eq!(merged.iter().filter(|p| p.name == b.name).count(), 1);
        }
        // Sin cambios si ya está completo.
        let (merged2, changed2) = merge_profiles(merged.clone(), &[]);
        assert!(!changed2);
        assert_eq!(merged2.len(), merged.len());
    }

    #[test]
    fn merge_upgrades_legacy_builtin_patterns() {
        let (generic_name, old_generic) = LEGACY_BUILTIN_PATTERNS[0];
        let (_, old_apache) = LEGACY_BUILTIN_PATTERNS[1];
        let custom = r"^(?P<msg>.*)$";
        let stored = vec![
            LogProfile {
                name: generic_name.to_string(),
                pattern: old_generic.to_string(),
            },
            // Un perfil del usuario con el patrón antiguo copiado también se arregla.
            LogProfile {
                name: "Mi Apache".to_string(),
                pattern: old_apache.to_string(),
            },
            LogProfile {
                name: "Mío".to_string(),
                pattern: custom.to_string(),
            },
        ];
        let (merged, changed) = merge_profiles(stored, &[]);
        assert!(changed);
        let builtins = builtin_profiles();
        let current = |name: &str| {
            builtins
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.pattern.clone())
                .unwrap()
        };
        assert_eq!(merged[0].pattern, current(generic_name));
        assert_eq!(merged[1].name, "Mi Apache");
        assert_eq!(merged[1].pattern, current("Apache Combined"));
        assert_eq!(merged[2].pattern, custom);
        for (_, old) in LEGACY_BUILTIN_PATTERNS {
            assert!(merged.iter().all(|p| p.pattern != *old));
        }
        // Una segunda pasada ya no cambia nada.
        let (_, changed2) = merge_profiles(merged, &[]);
        assert!(!changed2);
    }

    #[test]
    fn merge_does_not_readd_deleted_builtins() {
        let deleted = vec!["Syslog".to_string()];
        let (merged, _) = merge_profiles(vec![], &deleted);
        assert!(merged.iter().all(|p| p.name != "Syslog"));
        assert_eq!(merged.len(), builtin_profiles().len() - 1);
    }

    #[test]
    fn merge_empty_seeds_builtins() {
        let (merged, changed) = merge_profiles(vec![], &[]);
        assert!(changed);
        assert_eq!(merged.len(), builtin_profiles().len());
    }

    #[test]
    fn builtin_samples_match_expected_groups() {
        // (perfil, línea de muestra, [(grupo, valor esperado)])
        let cases: &[(&str, &str, &[(&str, &str)])] = &[
            (
                "Logs UDA",
                "##| 2026/09/28 10:15:02:117 ~~ 99812 ~~ 10.0.0.7 ~~ USR01 ~~ PERF1 ~~ app01 ~~ Server1 ~~ Trace Subsystem ~~ 12 ~~ com.example.Service ~~ WARN ~~ Tiempo de respuesta alto ~~  |##",
                &[
                    ("timestamp", "2026/09/28 10:15:02:117"),
                    ("session", "99812"),
                    ("user", "USR01"),
                    ("subsystem", "Trace Subsystem"),
                    ("logger", "com.example.Service"),
                    ("level", "WARN"),
                    ("msg", "Tiempo de respuesta alto"),
                    ("extra", ""),
                ],
            ),
            (
                // Primera línea de una entrada de varias líneas: sin cierre.
                "Logs UDA",
                "##| 2026/09/28 10:15:03:001 ~~  ~~  ~~  ~~  ~~ app01 ~~ Server1 ~~ Trace Subsystem ~~ 0 ~~ com.example.Dao ~~ DEBUG ~~ SELECT *",
                &[("level", "DEBUG"), ("msg", "SELECT *"), ("extra", "<ausente>")],
            ),
            (
                "Genérico (timestamp level msg)",
                "2026-09-26 10:00:01 WARNING disk almost full",
                &[
                    ("timestamp", "2026-09-26 10:00:01"),
                    ("level", "WARNING"),
                    ("msg", "disk almost full"),
                ],
            ),
            (
                "Genérico (timestamp level msg)",
                "2026-09-26 10:00:01,5 ERROR: boom",
                &[
                    ("timestamp", "2026-09-26 10:00:01,5"),
                    ("level", "ERROR"),
                    ("msg", ": boom"),
                ],
            ),
            (
                // Una palabra que empieza por un nivel no es un nivel.
                "Genérico (timestamp level msg)",
                "INFORMATION del sistema",
                &[("level", "<ausente>"), ("msg", "INFORMATION del sistema")],
            ),
            (
                "Apache Combined",
                r#"127.0.0.1 - frank [10/Oct/2000:13:55:36 -0700] "GET /a.gif HTTP/1.0" 200 2326 "http://e.com/" "Mozilla/4.08""#,
                &[
                    ("host", "127.0.0.1"),
                    ("user", "frank"),
                    ("status", "200"),
                    ("size", "2326"),
                    ("referer", "http://e.com/"),
                    ("agent", "Mozilla/4.08"),
                ],
            ),
            (
                // Formato Common (sin referer ni agent): también casa.
                "Apache Combined",
                r#"127.0.0.1 - frank [10/Oct/2000:13:55:36 -0700] "GET /a.gif HTTP/1.0" 200 2326"#,
                &[("size", "2326"), ("referer", "<ausente>")],
            ),
            (
                "Nginx Access",
                r#"127.0.0.1 - frank [10/Oct/2000:13:55:36 -0700] "GET /a.gif HTTP/1.0" 200 2326 "http://e.com/" "Mozilla""#,
                &[
                    ("host", "127.0.0.1"),
                    ("user", "frank"),
                    ("request", "GET /a.gif HTTP/1.0"),
                    ("status", "200"),
                    ("agent", "Mozilla"),
                ],
            ),
            (
                "Spring Boot",
                "2026-09-26 10:00:01.123  INFO 12345 --- [            main] com.example.MyApp                          : Started application",
                &[
                    ("timestamp", "2026-09-26 10:00:01.123"),
                    ("level", "INFO"),
                    ("pid", "12345"),
                    ("logger", "com.example.MyApp"),
                    ("msg", "Started application"),
                ],
            ),
            (
                "Python logging",
                "2026-09-26 10:00:01,123 - myapp.module - INFO - Server started on port 8080",
                &[
                    ("timestamp", "2026-09-26 10:00:01,123"),
                    ("logger", "myapp.module"),
                    ("level", "INFO"),
                    ("msg", "Server started on port 8080"),
                ],
            ),
            (
                "Serilog (.NET)",
                "[10:00:01 INF] Server listening on port 8080",
                &[
                    ("timestamp", "10:00:01"),
                    ("level", "INF"),
                    ("msg", "Server listening on port 8080"),
                ],
            ),
            (
                "Syslog (RFC5424)",
                r#"<165>1 2026-09-26T10:00:01.123Z myhost myapp 1234 ID47 [exampleSDID@32473 iut="3"] Application started"#,
                &[
                    ("priority", "165"),
                    ("host", "myhost"),
                    ("app", "myapp"),
                    ("msg", "Application started"),
                ],
            ),
            (
                "JSON Pino (level, time, msg)",
                r#"{"level":30,"time":1729946401123,"pid":1234,"hostname":"web-1","msg":"request completed"}"#,
                &[
                    ("level", "30"),
                    ("timestamp", "1729946401123"),
                    ("msg", "request completed"),
                ],
            ),
            (
                "logfmt / Loki (ts, level, msg)",
                r#"ts=2026-09-26T10:00:01Z level=info msg="request completed" method=GET path=/"#,
                &[
                    ("timestamp", "2026-09-26T10:00:01Z"),
                    ("level", "info"),
                    ("msg", "request completed"),
                    ("extra", "method=GET path=/"),
                ],
            ),
            (
                "Kubernetes CRI (stdout/stderr)",
                "2026-09-26T10:00:01.123456789Z stdout F some log line here",
                &[
                    ("timestamp", "2026-09-26T10:00:01.123456789Z"),
                    ("stream", "stdout"),
                    ("flag", "F"),
                    ("msg", "some log line here"),
                ],
            ),
        ];
        let profiles = builtin_profiles();
        for (name, line, expects) in cases {
            let p = profiles
                .iter()
                .find(|p| p.name == *name)
                .unwrap_or_else(|| panic!("falta el perfil «{name}»"));
            let c = compile_profile(p).unwrap();
            let caps = c
                .regex
                .captures(line)
                .unwrap_or_else(|| panic!("perfil «{name}» no casa con la muestra"));
            for (group, want) in *expects {
                let got = caps
                    .name(group)
                    .map(|m| m.as_str())
                    .unwrap_or("<ausente>");
                assert_eq!(got, *want, "perfil «{name}» grupo «{group}»");
            }
        }
    }
}
