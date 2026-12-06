//! `cargo phrust bridge generate`: typed Rust clients from a PHP app's bridge schema.
//! `cargo phrust bridge adapters`: PHP adapter classes from a manifest of package calls.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phrust::{BridgeConfig, HttpBridge};

const USAGE: &str = "\
Write typed Rust clients for a PHP app's #[Expose] methods (preview)

USAGE:
    cargo phrust bridge generate --schema <FILE|URL> --out <DIR> [--check]
    cargo phrust bridge adapters --manifest <FILE> --out <DIR> [--check]

The schema comes from `php artisan phrust:schema --output schema.json`, or from the running PHP
app: --schema unix:///path/to/php.sock or http://127.0.0.1:8000. A URL needs the app's APP_KEY in
the environment, to sign the request (PHRUST_BRIDGE_PREFIX if the routes aren't under _phrust).

The command writes <DIR>/mod.rs; add `mod php;` (or the directory's name) to the Rust app.

`adapters` reads a phrust.bridge-adapters/1 or /2 manifest (third-party package calls, such as
the one cargo phrust generate writes to phrust/bridge-adapters.json) and writes one PHP class with
#[Expose] methods per PHP-hosted adapter into <DIR> (for example app/Phrust/Adapters), plus
services.php for phrust-bridge.services. Then generate the schema and the Rust clients as usual.

OPTIONS:
    --schema <FILE|URL>    Where to read the schema
    --manifest <FILE>      The adapter manifest (adapters)
    --out <DIR>            The directory of the generated module or PHP classes
    --check                Don't write; fail when the files aren't what would be generated
    -h, --help             Print this message

Docs: https://github.com/brf-tech/phrust/blob/main/docs/bridge.md
";

/// Runs `cargo phrust bridge <args>`.
pub fn run(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("generate") => match parse(&args[1..]) {
            Ok(None) => {
                print!("{USAGE}");
                ExitCode::SUCCESS
            }
            Ok(Some(options)) => match generate(&options) {
                Ok(code) => code,
                Err(message) => {
                    eprintln!("error: {message}");
                    ExitCode::FAILURE
                }
            },
            Err(message) => {
                eprintln!("error: {message}\n");
                eprint!("{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("adapters") => match parse_adapters(&args[1..]) {
            Ok(None) => {
                print!("{USAGE}");
                ExitCode::SUCCESS
            }
            Ok(Some(options)) => match adapters(&options) {
                Ok(code) => code,
                Err(message) => {
                    eprintln!("error: {message}");
                    ExitCode::FAILURE
                }
            },
            Err(message) => {
                eprintln!("error: {message}\n");
                eprint!("{USAGE}");
                ExitCode::from(2)
            }
        },
        Some(other) => {
            eprintln!("unknown bridge command `{other}`\n");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

struct Options {
    schema: String,
    out: PathBuf,
    check: bool,
}

fn parse(args: &[String]) -> Result<Option<Options>, String> {
    let (mut schema, mut out, mut check) = (None, None, false);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline
                .clone()
                .or_else(|| iter.next().cloned())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match flag {
            "-h" | "--help" => return Ok(None),
            "--schema" => schema = Some(value("--schema")?),
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            "--check" => check = true,
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }

    Ok(Some(Options {
        schema: schema.ok_or("--schema is required")?,
        out: out.ok_or("--out is required")?,
        check,
    }))
}

fn generate(options: &Options) -> Result<ExitCode, String> {
    let schema = phrust_bridge_gen::unwrap_schema(read_schema(&options.schema)?);
    let code = phrust_bridge_gen::generate(&schema)
        .map_err(|error| format!("{}: {error}", options.schema))?;
    let digest = phrust_bridge_gen::digest(&schema);
    let file = options.out.join("mod.rs");

    if options.check {
        let current = std::fs::read_to_string(&file)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if current == code {
            println!("{} is up to date ({digest})", file.display());
            return Ok(ExitCode::SUCCESS);
        }
        eprintln!(
            "{} is out of date: run `cargo phrust bridge generate --schema {} --out {}`",
            file.display(),
            options.schema,
            options.out.display()
        );
        return Ok(ExitCode::FAILURE);
    }

    std::fs::create_dir_all(&options.out)
        .map_err(|error| format!("{}: {error}", options.out.display()))?;
    std::fs::write(&file, code).map_err(|error| format!("{}: {error}", file.display()))?;
    println!("Wrote {} ({digest})", file.display());
    Ok(ExitCode::SUCCESS)
}

struct AdapterOptions {
    manifest: PathBuf,
    out: PathBuf,
    check: bool,
}

fn parse_adapters(args: &[String]) -> Result<Option<AdapterOptions>, String> {
    let (mut manifest, mut out, mut check) = (None, None, false);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline
                .clone()
                .or_else(|| iter.next().cloned())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match flag {
            "-h" | "--help" => return Ok(None),
            "--manifest" => manifest = Some(PathBuf::from(value("--manifest")?)),
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            "--check" => check = true,
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }

    Ok(Some(AdapterOptions {
        manifest: manifest.ok_or("--manifest is required")?,
        out: out.ok_or("--out is required")?,
        check,
    }))
}

fn adapters(options: &AdapterOptions) -> Result<ExitCode, String> {
    let source = options.manifest.display().to_string();
    let text =
        std::fs::read_to_string(&options.manifest).map_err(|error| format!("{source}: {error}"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{source} isn't JSON: {error}"))?;
    let files = phrust_bridge_gen::generate_adapters(&manifest)
        .map_err(|error| format!("{source}: {error}"))?;

    if options.check {
        let stale: Vec<String> = files
            .iter()
            .filter(|file| {
                let current = std::fs::read_to_string(options.out.join(&file.name))
                    .unwrap_or_default()
                    .replace("\r\n", "\n");
                current != file.content
            })
            .map(|file| options.out.join(&file.name).display().to_string())
            .collect();
        if stale.is_empty() {
            println!(
                "{} is up to date ({} files)",
                options.out.display(),
                files.len()
            );
            return Ok(ExitCode::SUCCESS);
        }
        eprintln!(
            "out of date: {}\nrun `cargo phrust bridge adapters --manifest {source} --out {}`",
            stale.join(", "),
            options.out.display()
        );
        return Ok(ExitCode::FAILURE);
    }

    std::fs::create_dir_all(&options.out)
        .map_err(|error| format!("{}: {error}", options.out.display()))?;
    for file in &files {
        let path = options.out.join(&file.name);
        std::fs::write(&path, &file.content)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    println!("Wrote {} files to {}", files.len(), options.out.display());
    Ok(ExitCode::SUCCESS)
}

fn read_schema(source: &str) -> Result<serde_json::Value, String> {
    if source.starts_with("http://")
        || source.starts_with("https://")
        || source.starts_with("unix://")
    {
        return fetch_schema(source);
    }
    let text =
        std::fs::read_to_string(Path::new(source)).map_err(|error| format!("{source}: {error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("{source} isn't JSON: {error}"))
}

/// Reads `GET /_phrust/schema` from the running PHP app, signed with APP_KEY from the
/// environment. The key is only used to sign; it isn't printed or written anywhere.
fn fetch_schema(url: &str) -> Result<serde_json::Value, String> {
    let app_key = std::env::var("APP_KEY")
        .ok()
        .filter(|key| !key.is_empty())
        .ok_or(
            "reading the schema from a URL needs APP_KEY in the environment (or use a schema file)",
        )?;
    let mut config = BridgeConfig::new(url);
    if let Ok(prefix) = std::env::var("PHRUST_BRIDGE_PREFIX")
        && !prefix.is_empty()
    {
        config.prefix = prefix.trim_matches('/').to_owned();
    }
    let bridge = HttpBridge::new(config, &app_key).map_err(|error| error.to_string())?;

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("couldn't start the runtime: {error}"))?
        .block_on(bridge.schema())
        .map_err(|error| format!("{url}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn options() {
        let options = parse(&args(&[
            "--schema",
            "schema.json",
            "--out=src/php",
            "--check",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            (options.schema.as_str(), options.out, options.check),
            ("schema.json", PathBuf::from("src/php"), true)
        );

        assert!(parse(&args(&["--help"])).unwrap().is_none());
        assert!(parse(&args(&["--out", "x"])).is_err());
        assert!(parse(&args(&["--schema", "x"])).is_err());
        assert!(parse(&args(&["--schema"])).is_err());
        assert!(parse(&args(&["--schema", "x", "--out", "y", "extra"])).is_err());

        let options = parse_adapters(&args(&[
            "--manifest=m.json",
            "--out",
            "app/Phrust/Adapters",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(options.manifest, PathBuf::from("m.json"));
        assert!(!options.check);
        assert!(parse_adapters(&args(&["--out", "x"])).is_err());
    }
}
