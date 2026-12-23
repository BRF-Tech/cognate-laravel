//! `cargo cognate bridge generate`: typed Rust clients from a PHP app's bridge schema.
//! `cargo cognate bridge adapters`: PHP adapter classes from a manifest of package calls.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cognate::{BridgeConfig, HttpBridge};

const USAGE: &str = "\
Write typed Rust clients for a PHP app's #[Expose] methods (preview)

USAGE:
    cargo cognate bridge generate --schema <FILE|URL> [--lang rust|php] --out <DIR> [--check]
    cargo cognate bridge adapters --manifest <FILE> [--host php|go] --out <DIR> [--check]

The schema comes from `php artisan cognate:schema --output schema.json`, or from the running PHP
app: --schema unix:///path/to/php.sock or http://127.0.0.1:8000. A URL needs the app's APP_KEY in
the environment, to sign the request (COGNATE_BRIDGE_PREFIX if the routes aren't under _cognate-bridge).

The command writes <DIR>/mod.rs; add `mod php;` (or the directory's name) to the Rust app.
With --lang php it writes PHP stubs of a package host's schema (a Go app's bridge.Host, from
`bridge adapters --host go`) instead: one <Service>Client.php per service in the namespace
--namespace, over Cognate\\Bridge\\Peer\\PeerClient.

`adapters` reads a cognate.bridge-adapters/1 or /2 manifest (third-party package calls, such as
the one cargo cognate generate writes to cognate/bridge-adapters.json) and writes one PHP class with
#[Expose] methods per PHP-hosted adapter into <DIR> (for example app/Cognate/Adapters), plus
services.php for cognate-bridge.services. Then generate the schema and the Rust clients as usual.
For a missing cognate/bridge-adapters.json, the PHP host writes nothing if the adjacent Go report
explicitly confirms zero adapter calls. In that case --check requires services.php to be absent.
With --host go it writes the Go package host's adapters for the Go-hosted ones instead: adapters.go
(the calls and the registry bridge.NewHost serves, in the Go package --package, default adapters)
and schema.json (the host's schema, in the PHP app's format and digest).

OPTIONS:
    --schema <FILE|URL>    Where to read the schema
    --lang <rust|php>      The clients' language (generate; default rust)
    --namespace <NS>       The PHP stubs' namespace (generate --lang php)
    --manifest <FILE>      The adapter manifest (adapters)
    --host <php|go>        Which host's adapters to write (adapters; default php)
    --package <NAME>       The Go package of --host go's files (default adapters)
    --out <DIR>            The directory of the generated module or PHP classes
    --check                Don't write; fail when the files aren't what would be generated
    -h, --help             Print this message

Docs: https://github.com/brf-tech/cognate-laravel/blob/main/docs/bridge.md
";

/// Runs `cargo cognate bridge <args>`.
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
    lang: String,
    namespace: Option<String>,
    check: bool,
}

fn parse(args: &[String]) -> Result<Option<Options>, String> {
    let (mut schema, mut out, mut check) = (None, None, false);
    let (mut lang, mut namespace) = ("rust".to_owned(), None);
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
            "--lang" => lang = value("--lang")?,
            "--namespace" => namespace = Some(value("--namespace")?),
            "--check" => check = true,
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    match (lang.as_str(), &namespace) {
        ("rust", None) => {}
        ("rust", Some(_)) => return Err("--namespace is for --lang php".to_owned()),
        ("php", None) => return Err("--lang php needs --namespace".to_owned()),
        ("php", Some(_)) => {}
        (other, _) => {
            return Err(format!(
                "--lang `{other}`: this version writes rust and php clients"
            ));
        }
    }

    Ok(Some(Options {
        schema: schema.ok_or("--schema is required")?,
        out: out.ok_or("--out is required")?,
        lang,
        namespace,
        check,
    }))
}

fn generate(options: &Options) -> Result<ExitCode, String> {
    let schema = cognate_bridge_gen::unwrap_schema(read_schema(&options.schema)?);
    if options.lang == "php" {
        let namespace = options.namespace.as_deref().unwrap_or_default();
        return generate_php(options, &schema, namespace);
    }
    let code = cognate_bridge_gen::generate(&schema)
        .map_err(|error| format!("{}: {error}", options.schema))?;
    let digest = cognate_bridge_gen::digest(&schema);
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
            "{} is out of date: run `cargo cognate bridge generate --schema {} --out {}`",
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

/// `--lang php`: one stub per service, written or checked like the adapters.
fn generate_php(
    options: &Options,
    schema: &serde_json::Value,
    namespace: &str,
) -> Result<ExitCode, String> {
    let files = cognate_bridge_gen::generate_php_clients(schema, namespace)
        .map_err(|error| format!("{}: {error}", options.schema))?;
    let digest = cognate_bridge_gen::digest(schema);
    if options.check {
        let stale: Vec<String> = files
            .iter()
            .filter(|file| {
                std::fs::read_to_string(options.out.join(&file.name))
                    .unwrap_or_default()
                    .replace("\r\n", "\n")
                    != file.content
            })
            .map(|file| options.out.join(&file.name).display().to_string())
            .collect();
        if stale.is_empty() {
            println!("{} is up to date ({digest})", options.out.display());
            return Ok(ExitCode::SUCCESS);
        }
        eprintln!(
            "out of date: {}\nrun `cargo cognate bridge generate --schema {} --lang php --namespace {namespace} --out {}`",
            stale.join(", "),
            options.schema,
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
    println!(
        "Wrote {} files to {} ({digest})",
        files.len(),
        options.out.display()
    );
    Ok(ExitCode::SUCCESS)
}

struct AdapterOptions {
    manifest: PathBuf,
    out: PathBuf,
    host: String,
    package: String,
    check: bool,
}

fn parse_adapters(args: &[String]) -> Result<Option<AdapterOptions>, String> {
    let (mut manifest, mut out, mut check) = (None, None, false);
    let (mut host, mut package) = ("php".to_owned(), None);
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
            "--host" => host = value("--host")?,
            "--package" => package = Some(value("--package")?),
            "--check" => check = true,
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    if !matches!(host.as_str(), "php" | "go") {
        return Err(format!(
            "--host `{host}`: this version writes php and go hosts' adapters"
        ));
    }
    if package.is_some() && host != "go" {
        return Err("--package is for --host go".to_owned());
    }

    Ok(Some(AdapterOptions {
        manifest: manifest.ok_or("--manifest is required")?,
        out: out.ok_or("--out is required")?,
        host,
        package: package.unwrap_or_else(|| "adapters".to_owned()),
        check,
    }))
}

// A broken link still occupies the path. Only an absent entry qualifies.
fn missing(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

// Decode the evidence as typed fields. Repeated keys, missing counts and null
// lists must not turn a broken report into a successful installation.
fn confirms_no_adapters(data: &[u8]) -> bool {
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Evidence {
        schema: String,
        target: Target,
        summary: Summary,
        bridge: Bridge,
        units: Vec<Unit>,
    }
    #[derive(Deserialize)]
    struct Target {
        id: String,
        version: String,
    }
    #[derive(Deserialize)]
    struct Summary {
        units: usize,
    }
    #[derive(Deserialize)]
    struct Bridge {
        wired: Counts,
    }
    #[derive(Default, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Counts {
        adapter_call: usize,
        #[serde(default)]
        http_forward: usize,
        #[serde(default)]
        tenant_context: usize,
        #[serde(default)]
        session_write: usize,
    }
    #[derive(Deserialize)]
    struct Unit {
        kind: String,
        id: String,
        status: String,
        #[serde(default)]
        bridged: Vec<Call>,
    }
    #[derive(Deserialize)]
    struct Call {
        strategy: String,
    }

    // Serde also accepts positional arrays for structs. Check the object
    // boundaries separately so a zero in an array cannot stand in for an
    // explicit adapter_call key. Decode the original bytes below to detect
    // duplicate keys, which a JSON value alone would silently collapse.
    fn has_objects(data: &[u8]) -> bool {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else {
            return false;
        };
        value["target"].is_object()
            && value["summary"].is_object()
            && value["bridge"]["wired"].is_object()
            && value["units"].as_array().is_some_and(|units| {
                units.iter().all(|unit| {
                    unit.is_object()
                        && unit["bridged"]
                            .as_array()
                            .is_none_or(|calls| calls.iter().all(serde_json::Value::is_object))
                })
            })
    }
    if !has_objects(data) {
        return false;
    }
    let Ok(report) = serde_json::from_slice::<Evidence>(data) else {
        return false;
    };
    if report.schema != "cognate.generate/2"
        || report.target.id != "laravel-go"
        || report.target.version.trim().is_empty()
        || report.units.is_empty()
        || report.summary.units != report.units.len()
    {
        return false;
    }

    // Only count actual calls. A gap can also name an adapter.
    let mut wired = Counts::default();
    for unit in report.units {
        if unit.kind.trim().is_empty()
            || unit.id.trim().is_empty()
            || !matches!(
                unit.status.as_str(),
                "generated" | "forwarded" | "partial" | "kept-in-PHP" | "needs_decision"
            )
        {
            return false;
        }
        for call in unit.bridged {
            match call.strategy.as_str() {
                "http_forward" => wired.http_forward += 1,
                "tenant_context" => wired.tenant_context += 1,
                "session_write" => wired.session_write += 1,
                _ => return false,
            }
        }
    }
    report.bridge.wired == wired
}

fn go_reports_no_adapters(manifest: &Path) -> bool {
    // Path::ends_with normalizes a trailing separator or dot.
    if !manifest.ends_with("cognate/bridge-adapters.json")
        || !manifest.as_os_str().as_encoded_bytes().ends_with(b".json")
        || !missing(manifest)
    {
        return false;
    }
    let path = manifest.with_file_name("report.json");
    path.symlink_metadata().is_ok_and(|meta| meta.is_file())
        && std::fs::read(path).is_ok_and(|data| confirms_no_adapters(&data))
}

fn adapters(options: &AdapterOptions) -> Result<ExitCode, String> {
    let source = options.manifest.display().to_string();
    if options.manifest.metadata().is_ok_and(|m| !m.is_file()) {
        return Err(format!("{source} is not a regular file"));
    }
    let text = match std::fs::read_to_string(&options.manifest) {
        Ok(text) => text,
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && options.host == "php"
                && go_reports_no_adapters(&options.manifest) =>
        {
            let services = options.out.join("services.php");
            if options.check && !missing(&services) {
                return Err(format!("expected {} to be absent", services.display()));
            }
            println!("The generated Go app makes no PHP adapter calls, so no files were written.");
            return Ok(ExitCode::SUCCESS);
        }
        Err(error) => return Err(format!("{source}: {error}")),
    };
    let manifest: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{source} isn't JSON: {error}"))?;
    let files: Vec<(String, String)> = if options.host == "go" {
        cognate_bridge_gen::generate_go_host(&manifest, &options.package)
            .map_err(|error| format!("{source}: {error}"))?
            .into_iter()
            .map(|file| (file.name, file.content))
            .collect()
    } else {
        cognate_bridge_gen::generate_adapters(&manifest)
            .map_err(|error| format!("{source}: {error}"))?
            .into_iter()
            .map(|file| (file.name, file.content))
            .collect()
    };

    if options.check {
        let stale: Vec<String> = files
            .iter()
            .filter(|(name, content)| {
                let current = std::fs::read_to_string(options.out.join(name))
                    .unwrap_or_default()
                    .replace("\r\n", "\n");
                current != *content
            })
            .map(|(name, _)| options.out.join(name).display().to_string())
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
            "out of date: {}\nrun `cargo cognate bridge adapters --manifest {source} --host {} --out {}`",
            stale.join(", "),
            options.host,
            options.out.display()
        );
        return Ok(ExitCode::FAILURE);
    }

    std::fs::create_dir_all(&options.out)
        .map_err(|error| format!("{}: {error}", options.out.display()))?;
    for (name, content) in &files {
        let path = options.out.join(name);
        std::fs::write(&path, content).map_err(|error| format!("{}: {error}", path.display()))?;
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

/// Reads `GET /_cognate-bridge/schema` from the running PHP app, signed with APP_KEY from the
/// environment. The key is only used to sign; it isn't printed or written anywhere.
fn fetch_schema(url: &str) -> Result<serde_json::Value, String> {
    let app_key = std::env::var("APP_KEY")
        .ok()
        .filter(|key| !key.is_empty())
        .ok_or(
            "reading the schema from a URL needs APP_KEY in the environment (or use a schema file)",
        )?;
    let mut config = BridgeConfig::new(url);
    if let Ok(prefix) = std::env::var("COGNATE_BRIDGE_PREFIX")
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
            "app/Cognate/Adapters",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(options.manifest, PathBuf::from("m.json"));
        assert!(!options.check);
        assert!(parse_adapters(&args(&["--out", "x"])).is_err());
    }
}
