//! YAML (1.2 core schema) on top of saphyr-parser events. Anchors, aliases, custom tags and
//! multiple documents are rejected so every value has exactly one place in the file.
use super::{Node, ParseError, text};

mod patch;
mod scalar;
mod tree;
mod write;

pub use scalar::{float_text, is_integer, typed};

pub fn parse(source: &str) -> Result<Node, ParseError> {
    Ok(tree::build(source)?.map_or(Node::Object { entries: Vec::new() }, |(_, node)| node))
}

pub fn patch(source: &str, current: &Node, document: &Node) -> String {
    let root = match tree::build(source) {
        Ok(Some((root, _))) => root,
        // a file with only comments keeps them above the new document
        Ok(None) => {
            let mut out = source.to_string();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(text::eol(source));
            }
            out.push_str(&emit(source, document));
            return out;
        }
        Err(_) => return emit(source, document),
    };

    let mut patcher = patch::Patcher::new(source, write::Style::detect(source, &root));
    if !patcher.update(&root, current, document, patch::Slot::Root) {
        return emit(source, document);
    }
    patcher.finish().unwrap_or_else(|| emit(source, document))
}

pub fn emit(source: &str, document: &Node) -> String {
    let style = match tree::build(source) {
        Ok(Some((root, _))) => write::Style::detect(source, &root),
        _ => write::Style::default(),
    };
    text::with_eol(&format!("{}\n", write::root(document, 0, style)), text::eol(source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::{Entry, Format};

    fn apply(source: &str, document: &Node) -> String {
        let written = Format::Yaml.apply(source, document).unwrap();
        assert_eq!(parse(&written).unwrap(), *document, "round trip of:\n{written}");
        written
    }

    /// Replaces the value at `path` (keys, or indexes for arrays).
    fn set(node: &mut Node, path: &[&str], value: Node) {
        *get(node, path) = value;
    }

    fn get<'a>(node: &'a mut Node, path: &[&str]) -> &'a mut Node {
        path.iter().fold(node, |node, part| match node {
            Node::Object { entries } => {
                &mut entries.iter_mut().find(|entry| entry.key == *part).unwrap().value
            }
            Node::Array { items } => &mut items[part.parse::<usize>().unwrap()],
            _ => panic!("not a collection"),
        })
    }

    fn entries<'a>(node: &'a mut Node, path: &[&str]) -> &'a mut Vec<Entry> {
        match get(node, path) {
            Node::Object { entries } => entries,
            _ => panic!("not an object"),
        }
    }

    fn items<'a>(node: &'a mut Node, path: &[&str]) -> &'a mut Vec<Node> {
        match get(node, path) {
            Node::Array { items } => items,
            _ => panic!("not an array"),
        }
    }

    fn int(value: &str) -> Node {
        Node::Integer {
            value: value.into(),
        }
    }

    const PAPER: &str = "\
# This is the main configuration file for Bukkit.
# As you can see, there's actually not that much to configure without any plugins.

settings:
  # Whether the end is enabled
  allow-end: true
  warn-on-overload: true
  permissions-file: permissions.yml
  update-folder: update
  connection-throttle: 4000
  query-plugins: true
  shutdown-message: 'Server closed'
  minimum-api: none
spawn-limits:
  monsters: 70
  animals: 10
chunk-gc:
  period-in-ticks: 600
ticks-per:
  animal-spawns: 400
  autosave: 6000
aliases: now-in-commands.yml
worlds:
- world
- world_nether   # the nether
- world_the_end
motd: |
  Welcome!
  Have fun
";

    #[test]
    fn reads_values_and_comments() {
        let document = parse(PAPER).unwrap();
        let Node::Object { entries } = &document else {
            panic!("root is not an object");
        };
        assert_eq!(entries[0].key, "settings");
        assert_eq!(entries[0].comment, None);
        let Node::Object { entries: settings } = &entries[0].value else {
            panic!("settings is not an object");
        };
        assert_eq!(settings[0].comment.as_deref(), Some("Whether the end is enabled"));
        assert_eq!(settings[4].value, int("4000"));
        assert_eq!(settings[6].value, Node::string("Server closed"));
        assert_eq!(entries[5].value, Node::Array {
            items: vec![
                Node::string("world"),
                Node::string("world_nether"),
                Node::string("world_the_end"),
            ],
        });
        assert_eq!(entries[6].value, Node::string("Welcome!\nHave fun\n"));
    }

    #[test]
    fn unchanged_document_is_byte_identical() {
        let document = parse(PAPER).unwrap();
        assert_eq!(apply(PAPER, &document), PAPER);
    }

    #[test]
    fn scalar_edits_keep_style_and_comments() {
        let mut document = parse(PAPER).unwrap();
        set(&mut document, &["settings", "allow-end"], Node::Boolean { value: false });
        set(&mut document, &["settings", "shutdown-message"], Node::string("Bye, it's late"));
        set(&mut document, &["worlds", "1"], Node::string("nether: hot"));
        set(&mut document, &["spawn-limits", "monsters"], Node::string("yes"));
        let expected = PAPER
            .replace("allow-end: true", "allow-end: false")
            .replace("'Server closed'", "'Bye, it''s late'")
            .replace("- world_nether   #", "- 'nether: hot'   #")
            .replace("monsters: 70", "monsters: 'yes'");
        assert_eq!(apply(PAPER, &document), expected);
    }

    /// Lines from spigot.yml, bukkit.yml and Paper's world defaults.
    const SPIGOT: &str = "\
# This is the main configuration file for Spigot.
config-version: 12
settings:
  timeout-time: 60   # seconds
  restart-script: ./start.sh
  attribute:
    maxHealth:
      max: 1024.0
messages:
  whitelist: You are not whitelisted on this server!
  unknown-command: 'Unknown command. Type \"/help\" for help.'
  outdated-client: \"Outdated client! Please use {0}\"
world-settings:
  default:
    # the server.properties value when `default`
    view-distance: default
    mob-spawn-range: 8
    hopper-can-load-chunks: no
    feature-seeds: 0042
    entity-activation-range: {animals: 32, monsters: default}
commands:
  spam-exclusions:
  - /skill
  - default   # all
  - '10'
  replace-commands: [setblock, summon, '0']
minimum-api: 1.21.4
";

    /// What the form sends when `text` is typed over the value at `path`.
    fn type_over(source: &str, path: &[&str], text: &str) -> String {
        let mut document = parse(source).unwrap();
        let node = get(&mut document, path);
        *node = Node::String {
            value: text.into(),
            plain: !matches!(node, Node::String { plain: false, .. }),
        };
        Format::Yaml.apply(source, &document).unwrap()
    }

    #[test]
    fn typed_values_are_saved_as_if_typed_in_the_file() {
        let view_distance: &[&str] = &["world-settings", "default", "view-distance"];
        let whitelist: &[&str] = &["messages", "whitelist"];
        let unknown_command: &[&str] = &["messages", "unknown-command"];
        let range: &[&str] = &["world-settings", "default", "entity-activation-range"];
        let range = |key| [range, &[key]].concat();
        let spam = |index| vec!["commands", "spam-exclusions", index];
        let replace = |index| vec!["commands", "replace-commands", index];

        // (path, typed text, text of the changed line, the same after saving)
        let mut cases: Vec<(Vec<&str>, &str, &str, String)> = Vec::new();
        for (typed, written) in [
            ("10", "10"),
            (" 10 ", "10"),
            ("-1", "-1"),
            ("1.10", "1.10"),
            ("1e3", "1e3"),
            ("007", "007"),
            ("0x1F", "0x1F"),
            ("123456789012345678901234567890", "123456789012345678901234567890"),
            ("1_000", "1_000"),
            ("true", "true"),
            ("yes", "yes"),
            ("off", "off"),
            ("null", "null"),
            ("12:30", "12:30"),
            ("world", "world"),
        ] {
            let after = format!("view-distance: {written}");
            cases.push((view_distance.to_vec(), typed, "view-distance: default", after));
        }
        for (typed, written) in [
            ("Note: closed", "'Note: closed'"),
            ("Closed #2", "'Closed #2'"),
            ("#closed", "'#closed'"),
            ("https://a.b/#c", "https://a.b/#c"),
            ("Closed ", "'Closed '"),
            ("- closed", "'- closed'"),
            ("", "''"),
        ] {
            let after = format!("whitelist: {written}");
            let before = "whitelist: You are not whitelisted on this server!";
            cases.push((whitelist.to_vec(), typed, before, after));
        }
        for text in ["10", "1.10", "007", "true", "no", "null", ""] {
            let single = "'Unknown command. Type \"/help\" for help.'";
            cases.push((unknown_command.to_vec(), text, single, format!("'{text}'")));
            let double = "\"Outdated client! Please use {0}\"";
            let path = vec!["messages", "outdated-client"];
            cases.push((path, text, double, format!("\"{text}\"")));
        }
        for (path, typed, before, after) in [
            (vec!["settings", "timeout-time"], "default", "60   #", "default   #"),
            (vec!["settings", "attribute", "maxHealth", "max"], "2048", "1024.0", "2048"),
            (vec!["world-settings", "default", "mob-spawn-range"], "4.5", "range: 8", "range: 4.5"),
            (
                vec!["world-settings", "default", "hopper-can-load-chunks"],
                "yes",
                "chunks: no",
                "chunks: yes",
            ),
            (vec!["world-settings", "default", "feature-seeds"], "0043", "0042", "0043"),
            (range("animals"), "default", "animals: 32", "animals: default"),
            (range("monsters"), "16", "monsters: default", "monsters: 16"),
            (range("monsters"), "a, b", "monsters: default", "monsters: 'a, b'"),
            (spam("1"), "10", "- default   #", "- 10   #"),
            (spam("1"), "a: b", "- default   #", "- 'a: b'   #"),
            (spam("2"), "20", "- '10'", "- '20'"),
            (replace("0"), "5", "[setblock,", "[5,"),
            (replace("2"), "1", "'0']", "'1']"),
            (vec!["minimum-api"], "1.21.10", "1.21.4", "1.21.10"),
        ] {
            cases.push((path, typed, before, after.to_string()));
        }

        for source in [SPIGOT.to_string(), SPIGOT.replace('\n', "\r\n")] {
            for (path, typed, before, after) in &cases {
                assert_eq!(source.matches(before).count(), 1, "{before}");
                assert_eq!(
                    type_over(&source, path, typed),
                    source.replace(before, after),
                    "{path:?} -> {typed:?}"
                );
            }
        }
    }

    #[test]
    fn text_chosen_for_a_new_value_stays_text() {
        let mut document = parse("a: default\n").unwrap();
        entries(&mut document, &[]).push(Entry::new("b", Node::string("10"), None));
        assert_eq!(apply("a: default\n", &document), "a: default\nb: '10'\n");
    }

    #[test]
    fn items_edited_to_equal_their_neighbours_keep_their_type_and_comment() {
        let quoted = |value: &str| Node::string(value);
        let plain = |value: &str| Node::String { value: value.into(), plain: true };
        let cases = [
            (
                "- default # a\n- 'yes' # b\n",
                vec![plain("yes"), quoted("yes")],
                "- yes # a\n- 'yes' # b\n",
            ),
            (
                "- 'x' # a\n- yes # b\n",
                vec![quoted("yes"), plain("yes")],
                "- 'yes' # a\n- yes # b\n",
            ),
            (
                "- a # a\n- default # b\n- 10 # c\n",
                vec![plain("a"), plain("10"), plain("10")],
                "- a # a\n- 10 # b\n- 10 # c\n",
            ),
            // with another change in the same save
            (
                "- default # a\n- 'yes' # b\n- '20' # c\n",
                vec![plain("yes"), quoted("yes"), quoted("30")],
                "- yes # a\n- 'yes' # b\n- '30' # c\n",
            ),
            (
                "- default # a\n- 'yes' # b\n- 'no' # c\n",
                vec![plain("yes"), quoted("no"), quoted("no")],
                "- yes # a\n- 'no' # b\n- 'no' # c\n",
            ),
        ];
        for (source, items, expected) in cases {
            let saved = Format::Yaml.apply(source, &Node::Array { items });
            assert_eq!(saved.as_deref(), Ok(expected), "{source}");
        }
    }

    #[test]
    fn moved_items_keep_their_type() {
        let lines = ["- yes", "- '10'", "- 0042", "- 'off'", "- 1_000", "- '2026-01-31 18:00'"];
        let mut document = parse(&lines.join("\n")).unwrap();
        items(&mut document, &[]).reverse();
        let mut reversed = lines;
        reversed.reverse();
        assert_eq!(apply(&lines.join("\n"), &document), reversed.join("\n"));
    }

    #[test]
    fn multi_line_strings_use_literal_blocks() {
        let mut document = parse(PAPER).unwrap();
        set(&mut document, &["motd"], Node::string("Hello\nWorld"));
        set(&mut document, &["aliases"], Node::string("a\nb\n"));
        let expected = PAPER
            .replace("aliases: now-in-commands.yml", "aliases: |\n  a\n  b")
            .replace("motd: |\n  Welcome!\n  Have fun", "motd: |-\n  Hello\n  World");
        assert_eq!(apply(PAPER, &document), expected);
    }

    #[test]
    fn adds_and_removes_entries_in_nested_containers() {
        let mut document = parse(PAPER).unwrap();
        entries(&mut document, &["settings"]).retain(|entry| entry.key != "update-folder");
        entries(&mut document, &["spawn-limits"]).push(Entry::new("water-animals", int("5"), None));
        items(&mut document, &["worlds"]).remove(0);
        items(&mut document, &["worlds"]).push(Node::string("creative"));
        entries(&mut document, &["chunk-gc"]).push(Entry::new(
            "limits",
            Node::Object {
                entries: vec![Entry::new("max", int("8"), None)],
            },
            None,
        ));
        entries(&mut document, &[]).push(Entry::new(
            "groups",
            Node::Array {
                items: vec![Node::string("admin"), Node::string("true")],
            },
            None,
        ));
        let expected = PAPER
            .replace("  update-folder: update\n", "")
            .replace("  animals: 10\n", "  animals: 10\n  water-animals: 5\n")
            .replace("- world\n- world_nether", "- world_nether")
            .replace("- world_the_end\n", "- world_the_end\n- creative\n")
            .replace(
                "  period-in-ticks: 600\n",
                "  period-in-ticks: 600\n  limits:\n    max: 8\n",
            )
            .replace("  Have fun\n", "  Have fun\ngroups:\n- admin\n- 'true'\n");
        assert_eq!(apply(PAPER, &document), expected);
    }

    #[test]
    fn removing_a_key_takes_its_own_comment() {
        let mut document = parse(PAPER).unwrap();
        entries(&mut document, &["settings"]).remove(0);
        let expected = PAPER.replace("  # Whether the end is enabled\n  allow-end: true\n", "");
        assert_eq!(apply(PAPER, &document), expected);

        // the file header is separated by a blank line, so it is not the key's comment
        let mut document = parse(PAPER).unwrap();
        entries(&mut document, &[]).remove(0);
        let start = PAPER.find("settings:").unwrap();
        let end = PAPER.find("spawn-limits:").unwrap();
        assert_eq!(apply(PAPER, &document), format!("{}{}", &PAPER[..start], &PAPER[end..]));
    }

    #[test]
    fn indented_sequences_and_flow_collections() {
        let source = "\
plugins:
    - name: Essentials   # core
      enabled: true
    - name: WorldEdit
      enabled: false
ports: [25565, 25566]
tags: {a: 1, b: two}
";
        let mut document = parse(source).unwrap();
        set(&mut document, &["plugins", "1", "enabled"], Node::Boolean { value: true });
        items(&mut document, &["plugins"]).push(Node::Object {
            entries: vec![
                Entry::new("name", Node::string("LuckPerms"), None),
                Entry::new("enabled", Node::Boolean { value: true }, None),
            ],
        });
        set(&mut document, &["ports", "1"], int("25570"));
        entries(&mut document, &["tags"]).push(Entry::new("c", Node::Null, None));
        let expected = "\
plugins:
    - name: Essentials   # core
      enabled: true
    - name: WorldEdit
      enabled: true
    - name: LuckPerms
      enabled: true
ports: [25565, 25570]
tags: {a: 1, b: two, c: null}
";
        assert_eq!(apply(source, &document), expected);
    }

    #[test]
    fn replaces_values_of_another_kind() {
        let source = "a: 1  # one\nb:\n  c: 2\nd:\n";
        let mut document = parse(source).unwrap();
        set(&mut document, &["a"], Node::Array {
            items: vec![int("1"), int("2")],
        });
        set(&mut document, &["b"], Node::string("flat"));
        set(&mut document, &["d"], Node::Object {
            entries: vec![Entry::new("e", Node::Array { items: vec![] }, None)],
        });
        assert_eq!(
            apply(source, &document),
            "a:\n  - 1\n  - 2  # one\nb: flat\nd:\n  e: []\n"
        );
    }

    #[test]
    fn crlf_files_stay_crlf() {
        let source = "# server\r\nname: Lobby\r\nlimits:\r\n  players: 20\r\n";
        let mut document = parse(source).unwrap();
        set(&mut document, &["limits", "players"], int("50"));
        entries(&mut document, &["limits"]).push(Entry::new("view", int("10"), None));
        assert_eq!(
            apply(source, &document),
            "# server\r\nname: Lobby\r\nlimits:\r\n  players: 50\r\n  view: 10\r\n"
        );
    }

    #[test]
    fn non_ascii_text_before_an_edit_keeps_offsets() {
        let source = "motd: \"§aWillkommen — 欢迎\" # grüß\nmax: 10\nnote: ok\n";
        let mut document = parse(source).unwrap();
        set(&mut document, &["max"], int("20"));
        set(&mut document, &["motd"], Node::string("§bHallo"));
        assert_eq!(
            apply(source, &document),
            "motd: \"§bHallo\" # grüß\nmax: 20\nnote: ok\n"
        );
    }

    #[test]
    fn empty_and_comment_only_files_get_a_document() {
        assert_eq!(parse("").unwrap(), Node::Object { entries: vec![] });
        let document = Node::Object {
            entries: vec![Entry::new("enabled", Node::Boolean { value: true }, None)],
        };
        assert_eq!(apply("", &document), "enabled: true\n");
        assert_eq!(apply("# notes", &document), "# notes\nenabled: true\n");
    }

    #[test]
    fn unsupported_yaml_is_a_parse_error_with_a_line() {
        let cases = [
            ("a: 1\na: 2\n", 2),
            ("base: &b 1\nother: *b\n", 1),
            ("a: 1\n---\nb: 2\n", 2),
            ("x: !custom 1\n", 1),
            ("? [a, b]\n: 1\n", 1),
        ];
        for (source, line) in cases {
            let error = parse(source).unwrap_err();
            assert_eq!(error.line, Some(line), "{source:?}: {}", error.message);
        }
    }

    #[test]
    fn core_tags_resolve_and_are_dropped_on_change() {
        let source = "port: !!str 25565\nid: !!int 7\n";
        let mut document = parse(source).unwrap();
        assert_eq!(document, Node::Object {
            entries: vec![
                Entry::new("port", Node::string("25565"), None),
                Entry::new("id", int("7"), None),
            ],
        });
        set(&mut document, &["port"], Node::string("25566"));
        assert_eq!(apply(source, &document), "port: '25566'\nid: !!int 7\n");
    }

    #[test]
    fn keep_chomping_blocks_own_their_empty_lines() {
        let source = "keep: |+\n  kept\n\nafter: 1\n";
        let mut document = parse(source).unwrap();
        entries(&mut document, &[]).insert(1, Entry::new("new", int("1"), None));
        assert_eq!(apply(source, &document), "keep: |+\n  kept\n\nnew: 1\nafter: 1\n");

        let mut document = parse(source).unwrap();
        entries(&mut document, &[]).remove(0);
        assert_eq!(apply(source, &document), "after: 1\n");
    }

    #[test]
    fn reordered_keys_reemit_the_mapping() {
        let source = "top: 1\nsection:\n  # first\n  a: 1\n  b: 2\n";
        let mut document = parse(source).unwrap();
        entries(&mut document, &["section"]).reverse();
        assert_eq!(apply(source, &document), "top: 1\nsection:\n  b: 2\n  a: 1\n");
    }
}
