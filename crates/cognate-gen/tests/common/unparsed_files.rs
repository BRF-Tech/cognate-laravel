//! An app file the PHP parser can't read in full: what is left of it isn't what PHP runs, so
//! nothing read from it is translated. Both targets' tests check each case on a copy of
//! translate-app.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::{Report, Status, Unit};

const CONTROLLER: &str = "app/Http/Controllers/PostController.php";
const CONSTRUCT: &str = "a PHP file the parser can't read in full";

pub struct Case {
    pub what: &'static str,
    /// The file that doesn't parse, and the line the report names.
    pub file: &'static str,
    pub line: u32,
    /// Every route answers 501, not only the controller's.
    pub whole_app: bool,
    change: fn(&Path),
}

pub const CASES: &[Case] = &[
    // The parser gives up 512 levels down and goes on after what it read: on its own, the rest of
    // the chain is a valid `if` over the last branches.
    Case {
        what: "an else-if chain of 520 branches",
        file: CONTROLLER,
        line: 0,
        whole_app: false,
        change: |app| {
            let chain: Vec<String> = (0..520)
                .map(|n| {
                    format!("if ($id === {n}) {{\n            return ['n' => {n}];\n        }}")
                })
                .collect();
            replace(
                app,
                CONTROLLER,
                "$post = Post::find($id) ?? Post::findOrFail(1);\n        abort_if($post->title === '', 404);\n\n        return redirect('/posts/'.$post->id);",
                &format!("{}\n\n        return ['n' => -1];", chain.join(" else ")),
            );
        },
    },
    Case {
        what: "a handler with an error in the middle",
        file: CONTROLLER,
        line: 25,
        whole_app: false,
        change: |app| {
            replace(
                app,
                CONTROLLER,
                "        $any = Post::query()->exists();\n",
                "        $any = = Post::query()->exists();\n",
            );
        },
    },
    // The same controller, named by a job: what the job does with it isn't known.
    Case {
        what: "a controller another file names",
        file: CONTROLLER,
        line: 25,
        whole_app: true,
        change: |app| {
            replace(
                app,
                CONTROLLER,
                "        $any = Post::query()->exists();\n",
                "        $any = = Post::query()->exists();\n",
            );
            replace(
                app,
                "app/Jobs/CheckPostCount.php",
                "<?php\n",
                "<?php\n// Counts what PostController shows.\n",
            );
        },
    },
    // A test directory isn't running code, unless running code names what is in it.
    Case {
        what: "a class of the test directory a job names",
        file: "app/tests/PostCounter.php",
        line: 4,
        whole_app: true,
        change: |app| {
            std::fs::create_dir_all(app.join("app/tests")).unwrap();
            std::fs::write(
                app.join("app/tests/PostCounter.php"),
                "<?php\nclass PostCounter\n{\n    public $n = = 1;\n}\n",
            )
            .unwrap();
            replace(
                app,
                "app/Jobs/CheckPostCount.php",
                "<?php\n",
                "<?php\n// Counts with PostCounter.\n",
            );
        },
    },
    Case {
        what: "a model's property",
        file: "app/Models/Post.php",
        line: 9,
        whole_app: true,
        change: |app| {
            replace(
                app,
                "app/Models/Post.php",
                "['title', 'published']",
                "['title' 'published']",
            );
        },
    },
    Case {
        what: "a route file",
        file: "routes/web.php",
        line: 6,
        whole_app: true,
        change: |app| {
            replace(
                app,
                "routes/web.php",
                "'Hello '.trim($name)",
                "'Hello '. .trim($name)",
            );
        },
    },
    Case {
        what: "a config file",
        file: "config/broken.php",
        line: 4,
        whole_app: true,
        change: |app| {
            std::fs::write(
                app.join("config/broken.php"),
                "<?php\nreturn [\n    'a' => 1,\n    'b' => => 2,\n];\n",
            )
            .unwrap();
        },
    },
];

/// A broken file that isn't the running app's own code: nothing changes.
pub fn write_unrelated(app: &Path) {
    for file in ["app/tests/BrokenTest.php", "app/node_modules/x/broken.php"] {
        let path = app.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "<?php\nclass Broken { function f( { } }\n").unwrap();
    }
}

/// The first difference between two outputs, by file, for a message one can read.
pub fn first_difference<'a>(
    expected: impl IntoIterator<Item = (&'a String, &'a String)>,
    got: impl IntoIterator<Item = (&'a String, &'a String)>,
) -> Option<String> {
    let expected: BTreeMap<_, _> = expected.into_iter().collect();
    let got: BTreeMap<_, _> = got.into_iter().collect();
    let paths: BTreeSet<_> = expected.keys().chain(got.keys()).collect();
    paths.into_iter().find_map(|path| {
        let (Some(e), Some(g)) = (expected.get(path), got.get(path)) else {
            let side = if got.contains_key(path) {
                "new"
            } else {
                "missing"
            };
            return Some(format!("{path} is {side}"));
        };
        let n = e.lines().zip(g.lines()).take_while(|(e, g)| e == g).count();
        (e != g).then(|| {
            format!(
                "{path}:{}: expected {:?}, got {:?}",
                n + 1,
                e.lines().nth(n),
                g.lines().nth(n)
            )
        })
    })
}

fn replace(app: &Path, file: &str, from: &str, to: &str) {
    let path = app.join(file);
    let source = std::fs::read_to_string(&path).unwrap();
    assert_eq!(source.matches(from).count(), 1, "{file}: {from}");
    std::fs::write(&path, source.replace(from, to)).unwrap();
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// A copy of translate-app's app (`from`) under `dir`, changed by `change`.
pub fn copy(from: &Path, dir: &Path, change: impl Fn(&Path)) -> PathBuf {
    let app = dir.join("app");
    copy_tree(from, &app);
    change(&app);
    app
}

impl Case {
    pub fn write(&self, from: &Path, dir: &Path) -> PathBuf {
        copy(from, dir, self.change)
    }

    /// `handlers`: the generated files that hold the controllers' handlers and the closures';
    /// `stub`: what a handler that answers 501 as a whole says; `answers`: what only a translated
    /// one does.
    pub fn check(&self, generated: &Generated, controller: &str, stub: &str, answers: &str) {
        let what = self.what;
        let report = &generated.report;
        let code = &generated
            .files
            .iter()
            .find(|f| f.path == controller)
            .unwrap_or_else(|| panic!("{what}: {controller}"))
            .contents;
        assert_eq!(code.matches(stub).count(), 4, "{what}: {code}");
        assert!(!code.contains(answers), "{what}: {code}");

        for action in ["index", "show", "stats", "first"] {
            let id = format!("handler:App\\Http\\Controllers\\PostController@{action}");
            let handler = unit(report, &id);
            self.names_the_file(handler);
            // The whole reason: nothing says part of the body was read or translated.
            assert_eq!(
                handler.reasons,
                [format!("501 stub: not translated yet: {CONSTRUCT}")],
                "{what}"
            );
        }
        for uri in ["posts", "posts/{post}", "posts/stats", "first/{id}"] {
            let route = unit(report, &format!("route:GET|HEAD {uri}"));
            stubbed(what, route);
            assert!(
                route
                    .reasons
                    .contains(&"handler body is a 501 stub (see its handler unit)".to_owned()),
                "{what}: {route:#?}"
            );
        }
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains(&format!("stops at {}:", self.file))),
            "{what}: {:?}",
            report.warnings
        );

        let own = |u: &&Unit| {
            u.id.starts_with("route:")
                && u.details.get("body").and_then(|b| b.as_str()) != Some("forwarded")
        };
        if self.whole_app {
            for u in report.units.iter().filter(own) {
                stubbed(what, u);
            }
            for u in &report.units {
                let ran_in_php =
                    u.details.get("body").and_then(|b| b.as_str()) == Some("forwarded");
                assert!(
                    u.status != Status::Generated || u.id == "migration:base" || ran_in_php,
                    "{what}: {u:#?}"
                );
            }
            self.names_the_file(unit(report, "job:App\\Jobs\\CheckPostCount"));
            self.names_the_file(unit(report, "model:App\\Models\\Post"));
        } else {
            for id in [
                "route:GET|HEAD hello/{name}",
                "handler:App\\Http\\Controllers\\UserController@store",
                "job:App\\Jobs\\CheckPostCount",
                "model:App\\Models\\Post",
            ] {
                let u = unit(report, id);
                assert!(
                    !u.gaps.iter().any(|g| g.construct == CONSTRUCT),
                    "{what}: {u:#?}"
                );
            }
        }
    }

    fn names_the_file(&self, u: &Unit) {
        let at = format!("{}:", self.file);
        let gap = u
            .gaps
            .iter()
            .find(|g| g.construct == CONSTRUCT)
            .unwrap_or_else(|| panic!("{}: {u:#?}", self.what));
        let location = gap.location.as_deref().unwrap_or_default();
        assert!(location.starts_with(&at), "{}: {u:#?}", self.what);
        assert!(gap.evidence.contains(location), "{}: {u:#?}", self.what);
        if self.line > 0 {
            assert_eq!(location, format!("{at}{}", self.line), "{}", self.what);
        }
        assert_ne!(u.status, Status::Generated, "{}: {u:#?}", self.what);
    }
}

fn stubbed(what: &str, u: &Unit) {
    assert_ne!(u.status, Status::Generated, "{what}: {u:#?}");
    assert_eq!(
        u.details.get("body").and_then(|b| b.as_str()),
        Some("stub"),
        "{what}: {u:#?}"
    );
}

fn unit<'a>(report: &'a Report, id: &str) -> &'a Unit {
    report
        .units
        .iter()
        .find(|u| u.id == id)
        .unwrap_or_else(|| panic!("{id}"))
}
