use clap::{Parser, Subcommand};
use std::path::PathBuf;
use tokio::sync::watch;
use vramd::config::{default_config_path, DaemonConfig, LogFormat};
use vramd::service::AppState;
use vramd::{api, auth, lifecycle, platform, service};

#[derive(Parser)]
#[command(
    name = "vramd",
    version,
    about = "V-RAM memory monitoring and optimization daemon"
)]
struct Cli {
    /// Path to vramd.toml (default: $XDG_CONFIG_HOME/vram/vramd.toml)
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the daemon (default).
    Run,
    /// Print one snapshot as JSON and exit.
    Snapshot,
    /// Print the platform capability report as JSON.
    Capabilities,
    /// Validate the configuration file and print the effective config.
    CheckConfig,
    /// Print the API token (creating it if needed). With --url, print a dashboard URL.
    Token {
        #[arg(long)]
        url: bool,
    },
    /// Print a reviewable zram setup plan with rollback steps. Executes nothing.
    ZramPlan {
        #[arg(long)]
        fraction: Option<f64>,
        #[arg(long, default_value = "zstd")]
        algorithm: String,
    },
}

fn init_logging(fmt: LogFormat) {
    let filter =
        tracing_subscriber::EnvFilter::try_from_env("VRAM_LOG").unwrap_or_else(|_| "info".into());
    let b = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    match fmt {
        LogFormat::Json => b.json().init(),
        LogFormat::Text => b.init(),
    }
}

fn main() {
    let cli = Cli::parse();
    let cfg_path = cli.config.unwrap_or_else(default_config_path);
    let cfg = match DaemonConfig::load(&cfg_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("vramd: {e}");
            std::process::exit(2);
        }
    };
    let code = match cli.cmd.unwrap_or(Cmd::Run) {
        Cmd::Run => {
            init_logging(cfg.log_format);
            run(cfg, cfg_path)
        }
        Cmd::Snapshot => print_json(
            platform::native_adapter()
                .snapshot()
                .map_err(|e| e.to_string()),
        ),
        Cmd::Capabilities => print_json(Ok::<_, String>(platform::native_adapter().capabilities())),
        Cmd::CheckConfig => {
            println!("# {} (valid)", cfg_path.display());
            print!("{}", toml::to_string_pretty(&cfg).unwrap());
            0
        }
        Cmd::Token { url } => match auth::load_or_create(&cfg.data_dir) {
            Ok(t) if url => {
                println!("http://{}/#token={t}", cfg.listen);
                0
            }
            Ok(t) => {
                println!("{t}");
                0
            }
            Err(e) => {
                eprintln!("vramd: cannot access token: {e}");
                1
            }
        },
        Cmd::ZramPlan {
            fraction,
            algorithm,
        } => zram_plan(&cfg, fraction, &algorithm),
    };
    std::process::exit(code);
}

fn print_json<T: serde::Serialize>(r: Result<T, String>) -> i32 {
    match r {
        Ok(v) => {
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
            0
        }
        Err(e) => {
            eprintln!("vramd: {e}");
            1
        }
    }
}

#[cfg(target_os = "linux")]
fn zram_plan(cfg: &DaemonConfig, fraction: Option<f64>, algorithm: &str) -> i32 {
    use vram_types::PlatformAdapter;
    let a = vram_platform_linux::LinuxAdapter::default();
    let s = match a.snapshot() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("vramd: {e}");
            return 1;
        }
    };
    let empty = vec![];
    match vram_platform_linux::zram_plan::plan(
        s.memory.total_physical.get(),
        fraction.unwrap_or(cfg.policy.budgets.max_compressed_fraction),
        algorithm,
        s.compressed_devices.observed().unwrap_or(&empty),
        s.swap_devices
            .observed()
            .map(|v| v.as_slice())
            .unwrap_or(&[]),
    ) {
        Ok(p) => {
            println!("# V-RAM zram plan — NOT executed. Review, then run manually as root (test in a VM first).");
            println!(
                "# Device size: {} MiB, algorithm: {}",
                p.device_size_bytes >> 20,
                p.algorithm
            );
            for w in &p.warnings {
                println!("# WARNING: {w}");
            }
            println!("\n# Apply:");
            p.apply.iter().for_each(|c| println!("{c}"));
            println!("\n# Verify:");
            p.verify.iter().for_each(|c| println!("{c}"));
            println!("\n# Rollback:");
            p.rollback.iter().for_each(|c| println!("{c}"));
            0
        }
        Err(e) => {
            eprintln!("vramd: {e}");
            1
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn zram_plan(_: &DaemonConfig, _: Option<f64>, _: &str) -> i32 {
    eprintln!("vramd: zram is Linux-only");
    1
}

fn run(cfg: DaemonConfig, cfg_path: PathBuf) -> i32 {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!(error = %e, "failed to start runtime");
            return 1;
        }
    };
    rt.block_on(async move {
        let token = match auth::load_or_create(&cfg.data_dir) {
            Ok(t) => t,
            Err(e) => {
                tracing::error!(error = %e, dir = %cfg.data_dir.display(), "cannot create API token");
                return 1;
            }
        };
        let db = cfg.data_dir.join("telemetry.db");
        let store = match vram_telemetry::TelemetryStore::open(&db) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, path = %db.display(), "cannot open telemetry database");
                return 1;
            }
        };
        let listen = cfg.listen;
        if !listen.ip().is_loopback() {
            tracing::warn!(%listen, "listening on a non-loopback address (allow_non_loopback = true)");
        }
        let state = match AppState::new(platform::native_adapter(), cfg, Some(cfg_path), store, token) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, "startup failed");
                return 1;
            }
        };
        let listener = match tokio::net::TcpListener::bind(listen).await {
            Ok(l) => l,
            Err(e) => {
                tracing::error!(error = %e, %listen, "cannot bind");
                return 1;
            }
        };
        state.event("info", "lifecycle", format!("vramd {} started", state.version));
        let (tx, rx) = watch::channel(false);
        let sampler = tokio::spawn(service::run_sampler(state.clone(), rx.clone()));
        tracing::info!(%listen, "API listening; run `vramd token --url` for the dashboard URL");
        lifecycle::sd_notify("READY=1");
        let app = api::router(state.clone());
        let mut rx2 = rx.clone();
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = rx2.changed().await;
        });
        let server = tokio::spawn(async move { server.await });
        lifecycle::shutdown_signal().await;
        lifecycle::sd_notify("STOPPING=1");
        let _ = tx.send(true);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), sampler).await;
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), server).await;
        {
            use vram_engine::MemoryCore;
            state.engine.lock().unwrap().shutdown();
        }
        state.event("info", "lifecycle", "vramd stopped cleanly");
        tracing::info!("shutdown complete");
        0
    })
}
