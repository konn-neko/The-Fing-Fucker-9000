//! Lantern command-line interface: self-hosted agent, cloud relay, diagnostics.

use clap::{Args, Parser, Subcommand};
use lantern_core::model::{FeatureFlags, ScanProfile, ScanProgress};
use lantern_core::{nat, net_info, scanner, stun, tools};
use lantern_server::state::{ServerConfig, ServerMode};
use lantern_server::{build_router, save_enrollment};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "lantern",
    version,
    about = "Lantern — cross-platform network discovery, monitoring and diagnostics agent",
    long_about = "Lantern finds and identifies every device on your network, monitors it over time, and offers diagnostics tools. It runs as a self-hosted agent with a web UI, or connects outbound to a Lantern relay for cloud-hosted access."
)]
struct Cli {
    /// Data directory (database, settings). Defaults to the OS user data directory.
    #[arg(long, global = true, env = "LANTERN_DATA_DIR")]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run the self-hosted agent and web UI
    Serve(ServeArgs),
    /// Run the cloud relay (control plane + tunnel server + portal)
    Relay(RelayArgs),
    /// Run a network scan from the terminal
    Scan(ScanArgs),
    /// Show local network interfaces, gateway and public IP
    Network(JsonFlag),
    /// Discover the public address and NAT mapping behaviour with STUN
    Stun(StunArgs),
    /// Ping a host
    Ping(PingArgs),
    /// Trace the network path to a host
    Traceroute(TraceArgs),
    /// Query DNS records
    Dns(DnsArgs),
    /// Scan TCP ports on a host
    Ports(PortsArgs),
    /// Look up domain or IP registration data (WHOIS)
    Whois(WhoisArgs),
    /// Send a Wake-on-LAN magic packet
    Wol(WolArgs),
    /// Measure internet speed
    Speedtest(SpeedArgs),
    /// Save relay enrollment settings for this agent
    Enroll(EnrollArgs),
    /// Reset an admin password (or create the first admin)
    ResetPassword(ResetPasswordArgs),
}

#[derive(Args, Debug)]
struct JsonFlag {
    /// Print JSON instead of human-readable text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct ServeArgs {
    /// Address to listen on. Use 0.0.0.0 to allow LAN access.
    #[arg(long, env = "LANTERN_BIND", default_value = "127.0.0.1")]
    bind: IpAddr,
    /// HTTP port for the API and web UI
    #[arg(long, env = "LANTERN_PORT", default_value_t = 9000)]
    port: u16,
    /// Disable login entirely. Only use on a trusted network or loopback.
    #[arg(long, env = "LANTERN_DISABLE_AUTH")]
    no_auth: bool,
    /// Trust X-Forwarded-* headers from a reverse proxy on this host
    #[arg(long)]
    trust_proxy: bool,
    /// Public URL of this agent, e.g. https://lantern.example.com
    #[arg(long, env = "LANTERN_PUBLIC_URL")]
    public_url: Option<String>,
    /// Try to create an UPnP/NAT-PMP port mapping for the HTTP port on startup
    #[arg(long)]
    map_port: bool,
}

#[derive(Args, Debug)]
struct RelayArgs {
    /// Address to listen on
    #[arg(long, env = "LANTERN_RELAY_BIND", default_value = "0.0.0.0")]
    bind: IpAddr,
    /// HTTP port for the relay portal and agent tunnels
    #[arg(long, env = "LANTERN_RELAY_PORT", default_value_t = 9100)]
    port: u16,
    /// Disable login on the relay portal (agent tokens are still required)
    #[arg(long, env = "LANTERN_DISABLE_AUTH")]
    no_auth: bool,
    /// Trust X-Forwarded-* headers from a reverse proxy on this host
    #[arg(long)]
    trust_proxy: bool,
    /// Public HTTPS URL of the relay, e.g. https://relay.example.com (used in enroll commands)
    #[arg(long, env = "LANTERN_RELAY_PUBLIC_URL")]
    public_url: Option<String>,
}

#[derive(Args, Debug)]
struct ScanArgs {
    /// Target IP or CIDR. Repeat for multiple targets. Defaults to the local network.
    #[arg(long, short = 't')]
    target: Vec<String>,
    /// Built-in profile: quick, balanced, deep, passive or quiet
    #[arg(long, short = 'p', default_value = "balanced")]
    profile: String,
    /// Override the port list, e.g. "22,80,443" or "1-1024" or "top:50"
    #[arg(long)]
    ports: Option<String>,
    /// Print JSON
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct StunArgs {
    /// STUN server (host:port). Repeat for multiple servers. Defaults to built-in servers.
    #[arg(long)]
    server: Vec<String>,
    /// Timeout per server in milliseconds
    #[arg(long, default_value_t = 2000)]
    timeout_ms: u64,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct PingArgs {
    host: String,
    #[arg(long, short = 'c', default_value_t = 4)]
    count: u32,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct TraceArgs {
    host: String,
    #[arg(long, default_value_t = 20)]
    max_hops: u8,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct DnsArgs {
    name: String,
    #[arg(long = "type", default_value = "A")]
    record_type: String,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct PortsArgs {
    host: String,
    /// Ports: "top:100", "1-1024", "22,80,443"
    #[arg(long, default_value = "top:100")]
    ports: String,
    #[arg(long, default_value_t = 500)]
    timeout_ms: u64,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct WhoisArgs {
    query: String,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct WolArgs {
    mac: String,
    #[arg(long)]
    broadcast: Option<String>,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct SpeedArgs {
    /// Duration of the download and upload phases, in seconds (3-12)
    #[arg(long, default_value_t = 5)]
    duration: u64,
    #[command(flatten)]
    output: JsonFlag,
}

#[derive(Args, Debug)]
struct EnrollArgs {
    /// Relay URL, e.g. wss://relay.example.com or https://relay.example.com
    #[arg(long)]
    relay: String,
    /// Enrollment token from the relay portal (starts with lr_)
    #[arg(long)]
    token: String,
    /// Name shown for this agent in the relay portal
    #[arg(long, default_value = "")]
    name: String,
}

#[derive(Args, Debug)]
struct ResetPasswordArgs {
    #[arg(long, default_value = "admin")]
    username: String,
    /// New password (or set LANTERN_NEW_PASSWORD)
    #[arg(long, env = "LANTERN_NEW_PASSWORD", hide_env_values = true)]
    password: String,
}

fn default_agent_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("LANTERN_DATA_DIR") {
        return PathBuf::from(dir);
    }
    #[cfg(windows)]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA"))
        {
            return PathBuf::from(base).join("Lantern");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("lantern");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".local/share/lantern");
        }
    }
    PathBuf::from("./lantern-data")
}

fn agent_data_dir(cli: &Cli) -> PathBuf {
    cli.data_dir.clone().unwrap_or_else(default_agent_data_dir)
}

fn relay_data_dir(cli: &Cli) -> PathBuf {
    cli.data_dir
        .clone()
        .unwrap_or_else(|| default_agent_data_dir().join("relay"))
}

fn print_json<T: serde::Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(s) => println!("{s}"),
        Err(e) => eprintln!("error: could not serialize output: {e}"),
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,lantern_server=info,lantern_core=warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .try_init();

    let cli = Cli::parse();
    if let Err(err) = run(cli).await {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<(), String> {
    match &cli.command {
        Commands::Serve(args) => cmd_serve(&cli, args).await,
        Commands::Relay(args) => cmd_relay(&cli, args).await,
        Commands::Scan(args) => cmd_scan(args).await,
        Commands::Network(flag) => cmd_network(flag).await,
        Commands::Stun(args) => cmd_stun(args).await,
        Commands::Ping(args) => cmd_ping(args).await,
        Commands::Traceroute(args) => cmd_traceroute(args).await,
        Commands::Dns(args) => cmd_dns(args).await,
        Commands::Ports(args) => cmd_ports(args).await,
        Commands::Whois(args) => cmd_whois(args).await,
        Commands::Wol(args) => cmd_wol(args).await,
        Commands::Speedtest(args) => cmd_speedtest(args).await,
        Commands::Enroll(args) => cmd_enroll(&cli, args),
        Commands::ResetPassword(args) => cmd_reset_password(&cli, args),
    }
}

// ---------------------------------------------------------------------------
// Serve / relay
// ---------------------------------------------------------------------------

fn print_bind_hints(bind: IpAddr, port: u16, public_url: Option<&str>) {
    println!(
        "  Local:   http://{}:{port}",
        if bind.is_unspecified() {
            if bind.is_ipv4() {
                "127.0.0.1".into()
            } else {
                "[::1]".into()
            }
        } else {
            bind.to_string()
        }
    );
    if bind.is_unspecified() {
        for iface in net_info::local_ipv4_interfaces() {
            if !iface.is_loopback && !iface.ip.is_link_local() {
                println!("  Network: http://{}:{port}", iface.ip);
            }
        }
    }
    if let Some(url) = public_url {
        println!("  Public:  {url}");
    }
}

async fn cmd_serve(cli: &Cli, args: &ServeArgs) -> Result<(), String> {
    let data_dir = agent_data_dir(cli);
    let addr = SocketAddr::new(args.bind, args.port);
    let listener = lantern_server::bind_listener(addr).await.map_err(|e| {
        format!("{e}. Is another Lantern instance already running, or is the port in use?")
    })?;
    let actual_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let mut config = ServerConfig::new(ServerMode::Agent, args.bind, actual_port, data_dir.clone());
    config.disable_auth = args.no_auth;
    config.trust_proxy = args.trust_proxy;
    config.public_url = args.public_url.clone();
    let state = lantern_server::create_state(config)?;

    println!("Lantern agent {}", state.version);
    println!("  Data:    {}", data_dir.display());
    print_bind_hints(args.bind, actual_port, args.public_url.as_deref());
    if args.no_auth {
        println!(
            "  Auth:    DISABLED (--no-auth). Anyone who can reach this port has admin access."
        );
    } else {
        let needs_setup = lantern_server::auth::user_count(&state.db).unwrap_or(0) == 0;
        println!(
            "  Auth:    {}",
            if needs_setup {
                "first-run setup — open the web UI to create an admin account"
            } else {
                "enabled (open the web UI to sign in)"
            }
        );
    }
    if args.public_url.is_none() && args.bind.is_loopback() {
        println!("  Access:  localhost only. For LAN access use --bind 0.0.0.0, or put a reverse proxy in front.");
    }
    println!(
        "  Proxy:   trusted X-Forwarded-* headers are {}",
        if args.trust_proxy {
            "ON"
        } else {
            "off (pass --trust-proxy behind Caddy/Nginx)"
        }
    );
    if args.map_port {
        if args.bind.is_loopback() {
            println!("  NAT:     --map-port only helps when the agent listens on 0.0.0.0; binding to loopback.");
        }
        let result = nat::map_port(actual_port, "tcp", 3600, "auto").await;
        println!("  NAT:     {}", result.message);
        if let Some(url) = result.url {
            println!("  Mapped:  {url}");
        }
    }
    println!("Press Ctrl+C to stop.");
    let app = build_router(state);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .map_err(|e| format!("server error: {e}"))
}

async fn cmd_relay(cli: &Cli, args: &RelayArgs) -> Result<(), String> {
    let data_dir = relay_data_dir(cli);
    let addr = SocketAddr::new(args.bind, args.port);
    let listener = lantern_server::bind_listener(addr).await?;
    let actual_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let mut config = ServerConfig::new(ServerMode::Relay, args.bind, actual_port, data_dir.clone());
    config.disable_auth = args.no_auth;
    config.trust_proxy = args.trust_proxy;
    config.public_url = args.public_url.clone();
    let state = lantern_server::create_state(config)?;
    println!("Lantern relay {}", state.version);
    println!("  Data:    {}", data_dir.display());
    print_bind_hints(args.bind, actual_port, args.public_url.as_deref());
    println!("  Agent tunnel endpoint: /relay/v1/agent (outbound WebSocket from agents)");
    if args.no_auth {
        println!("  Auth:    DISABLED (--no-auth) on the portal. Enrollment tokens are still required for agents.");
    } else {
        let needs_setup = lantern_server::auth::user_count(&state.db).unwrap_or(0) == 0;
        println!(
            "  Auth:    {}",
            if needs_setup {
                "first-run setup — open the portal to create the relay admin account"
            } else {
                "enabled (open the portal to sign in)"
            }
        );
    }
    if args.public_url.is_none() {
        println!("  Note:    Set --public-url https://relay.example.com (or run behind a TLS reverse proxy with --trust-proxy) so enroll commands contain a reachable wss:// URL.");
    }
    println!("Press Ctrl+C to stop.");
    let app = build_router(state);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .map_err(|e| format!("server error: {e}"))
}

// ---------------------------------------------------------------------------
// Scan & network info
// ---------------------------------------------------------------------------

async fn cmd_scan(args: &ScanArgs) -> Result<(), String> {
    let mut profile =
        ScanProfile::builtin(&args.profile.to_ascii_lowercase()).ok_or_else(|| {
            format!(
                "unknown profile '{}'. Use quick, balanced, deep, passive or quiet.",
                args.profile
            )
        })?;
    if let Some(ports) = &args.ports {
        profile.ports = ports.clone();
    }
    let features = FeatureFlags::default();
    let options = scanner::ScanOptions {
        profile: profile.clone(),
        targets: args.target.clone(),
        features,
    };
    let json_output = args.json;
    let progress: scanner::ProgressFn = Arc::new(move |p: ScanProgress| {
        if !json_output {
            eprintln!("[{:>3}%] {:<14} {}", p.percent, p.phase, p.message);
        }
    });
    let outcome = scanner::run_scan(&options, Some(progress), None)
        .await
        .map_err(|e| e.to_string())?;
    if args.json {
        print_json(&serde_json::json!({
            "profile": profile.name,
            "targets": outcome.targets,
            "scanned_hosts": outcome.scanned_hosts,
            "open_ports": outcome.open_ports,
            "started_at": outcome.started_at,
            "finished_at": outcome.finished_at,
            "devices": outcome.devices,
        }));
        return Ok(());
    }
    println!(
        "{} device(s) found on {} ({} addresses checked in {:.1}s)",
        outcome.devices.len(),
        outcome.targets.join(", "),
        outcome.scanned_hosts,
        (outcome.finished_at - outcome.started_at) as f32 / 1000.0
    );
    println!();
    for d in &outcome.devices {
        let flags = [
            d.is_gateway.then_some("gateway"),
            d.is_self.then_some("this agent"),
            d.is_randomized_mac.then_some("random MAC"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
        println!(
            "{}  {}",
            d.display_name(),
            if flags.is_empty() {
                String::new()
            } else {
                format!("({flags})")
            }
        );
        println!(
            "    IP {:<16} MAC {:<18} Type {} / {}",
            d.ip.clone().unwrap_or_else(|| "-".into()),
            d.mac.clone().unwrap_or_else(|| "-".into()),
            d.effective_type(),
            d.os_guess.clone().unwrap_or_else(|| "unknown OS".into())
        );
        if let Some(v) = &d.vendor {
            println!("    Vendor: {v}");
        }
        if !d.open_ports.is_empty() {
            let ports = d
                .open_ports
                .iter()
                .map(|p| format!("{}/{}", p.port, p.service))
                .collect::<Vec<_>>()
                .join(", ");
            println!("    Ports:  {ports}");
        }
        if !d.services.is_empty() {
            let svcs = d
                .services
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
                .join(", ");
            println!("    Services: {svcs}");
        }
        println!("    Seen via: {}", d.discovery_sources.join(", "));
        println!();
    }
    Ok(())
}

async fn cmd_network(flag: &JsonFlag) -> Result<(), String> {
    let (info, report) = stun::collect_network_info(true).await;
    if flag.json {
        print_json(&serde_json::json!({ "info": info, "stun": report }));
        return Ok(());
    }
    println!(
        "Host:       {} ({}, {})",
        info.hostname, info.os_label, info.arch
    );
    if let Some(name) = &info.primary_interface {
        println!(
            "Primary:    {} ({})",
            name,
            info.primary_ip.clone().unwrap_or_default()
        );
    }
    if let Some(subnet) = &info.subnet {
        println!("Subnet:     {subnet}");
    }
    println!(
        "Gateway:    {}",
        info.gateway.clone().unwrap_or_else(|| "not found".into())
    );
    println!(
        "DNS:        {}",
        if info.dns_servers.is_empty() {
            "not found".into()
        } else {
            info.dns_servers.join(", ")
        }
    );
    println!(
        "Public IP:  {}{}",
        info.public_ip.clone().unwrap_or_else(|| "unknown".into()),
        info.public_ip_source
            .as_ref()
            .map(|s| format!(" (via {s})"))
            .unwrap_or_default()
    );
    if let Some(w) = &info.wifi {
        println!(
            "Wi-Fi:      {} on {} · {}% · channel {}",
            w.ssid,
            w.interface,
            w.signal_percent
                .map(|p| p.to_string())
                .unwrap_or_else(|| "?".into()),
            w.channel.clone().unwrap_or_else(|| "?".into())
        );
    }
    if let Some(r) = &report {
        println!("NAT:        {} — {}", r.nat_type, r.note);
    }
    println!("\nInterfaces:");
    for i in &info.interfaces {
        println!(
            "  {:<12} {:<18} {:<18} {}",
            i.name,
            i.ipv4.join(", "),
            i.cidr.clone().unwrap_or_default(),
            if i.is_loopback {
                "loopback"
            } else if i.is_private {
                "private"
            } else {
                "public"
            }
        );
    }
    Ok(())
}

async fn cmd_stun(args: &StunArgs) -> Result<(), String> {
    let servers = if args.server.is_empty() {
        stun::default_servers()
    } else {
        args.server.clone()
    };
    let report = stun::stun_report(&servers, args.timeout_ms).await;
    if args.output.json {
        print_json(&report);
    } else {
        println!(
            "Public address: {}",
            report
                .mapped_address
                .clone()
                .unwrap_or_else(|| "unknown".into())
        );
        println!(
            "Local address:  {}",
            report
                .local_address
                .clone()
                .unwrap_or_else(|| "unknown".into())
        );
        println!(
            "NAT type:       {} (consistent mapping: {})",
            report.nat_type, report.consistent_mapping
        );
        println!("{}", report.note);
        println!();
        for s in &report.servers {
            match (&s.mapped_address, &s.error) {
                (Some(m), _) => println!(
                    "  {:<32} -> {:<24} {} ms",
                    s.server,
                    m,
                    s.rtt_ms.unwrap_or(0)
                ),
                (None, Some(e)) => println!("  {:<32} -> failed: {e}", s.server),
                _ => {}
            }
        }
    }
    if report.mapped_address.is_none() {
        return Err("no STUN server answered".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Diagnostics commands
// ---------------------------------------------------------------------------

async fn cmd_ping(args: &PingArgs) -> Result<(), String> {
    let result = tools::ping(&args.host, Some(args.count)).await?;
    if args.output.json {
        print_json(&result);
    } else {
        print!("{}", result.output);
        println!(
            "\n{} sent, {} received, {:.0}% loss{}",
            result.sent,
            result.received,
            result.loss_percent,
            result
                .avg_ms
                .map(|a| format!(", avg {a:.2} ms"))
                .unwrap_or_default()
        );
    }
    if result.received == 0 {
        return Err(format!("no reply from {}", args.host));
    }
    Ok(())
}

async fn cmd_traceroute(args: &TraceArgs) -> Result<(), String> {
    let result = tools::traceroute(&args.host, Some(args.max_hops)).await?;
    if args.output.json {
        print_json(&result);
    } else {
        print!("{}", result.output);
    }
    Ok(())
}

async fn cmd_dns(args: &DnsArgs) -> Result<(), String> {
    let result = tools::dns_lookup(&args.name, Some(&args.record_type)).await?;
    if args.output.json {
        print_json(&result);
    } else {
        for a in &result.answers {
            println!("{:<6} {}", a.record_type, a.value);
        }
    }
    Ok(())
}

async fn cmd_ports(args: &PortsArgs) -> Result<(), String> {
    let result =
        tools::port_scan(&args.host, Some(&args.ports), Some(args.timeout_ms), None).await?;
    if args.output.json {
        print_json(&result);
    } else {
        if result.ports.is_empty() {
            println!(
                "No open TCP ports found on {} among {} scanned.",
                result.host, result.scanned
            );
        }
        for p in &result.ports {
            println!(
                "{:<6}/tcp {:<20} {}",
                p.port,
                p.service,
                p.banner.clone().unwrap_or_default()
            );
        }
        println!(
            "\n{} open of {} scanned in {} ms",
            result.ports.len(),
            result.scanned,
            result.duration_ms
        );
    }
    Ok(())
}

async fn cmd_whois(args: &WhoisArgs) -> Result<(), String> {
    let result = tools::whois(&args.query).await?;
    if args.output.json {
        print_json(&result);
    } else {
        print!("{}", result.output);
    }
    Ok(())
}

async fn cmd_wol(args: &WolArgs) -> Result<(), String> {
    let targets = tools::wake_on_lan(&args.mac, args.broadcast.as_deref()).await?;
    if args.output.json {
        print_json(&serde_json::json!({ "mac": args.mac, "targets": targets }));
    } else {
        println!(
            "Magic packet for {} sent to: {}",
            args.mac,
            targets.join(", ")
        );
    }
    Ok(())
}

async fn cmd_speedtest(args: &SpeedArgs) -> Result<(), String> {
    eprintln!(
        "Running speed test (up to {}s download + {}s upload)…",
        args.duration.clamp(3, 12),
        args.duration.clamp(3, 12)
    );
    let result = tools::speedtest(Some(args.duration)).await?;
    if args.output.json {
        print_json(&result);
    } else {
        println!("Download: {:.2} Mbps", result.download_mbps);
        println!("Upload:   {:.2} Mbps", result.upload_mbps);
        println!(
            "Ping:     {:.1} ms (jitter {:.1} ms)",
            result.ping_ms, result.jitter_ms
        );
        println!("Server:   {}", result.server);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Enrollment & password recovery
// ---------------------------------------------------------------------------

fn cmd_enroll(cli: &Cli, args: &EnrollArgs) -> Result<(), String> {
    let data_dir = agent_data_dir(cli);
    let (base, name) = save_enrollment(&data_dir, &args.relay, &args.token, &args.name)?;
    println!("Saved relay enrollment for agent '{name}'.");
    println!("  Relay:    {base}");
    println!("  Data:     {}", data_dir.display());
    println!();
    println!("Start (or restart) the agent: lantern serve");
    println!(
        "The agent will connect outbound to {base}/relay/v1/agent — no port forwarding is needed."
    );
    Ok(())
}

fn cmd_reset_password(cli: &Cli, args: &ResetPasswordArgs) -> Result<(), String> {
    let data_dir = agent_data_dir(cli);
    std::fs::create_dir_all(&data_dir)
        .map_err(|e| format!("could not create data directory: {e}"))?;
    let db = lantern_core::Db::open(&data_dir.join("lantern.db"))?;
    if lantern_server::auth::user_count(&db)? == 0 {
        let user = lantern_server::auth::create_user(&db, &args.username, &args.password, "admin")?;
        println!("Created admin user '{}'.", user.username);
    } else {
        lantern_server::auth::reset_user_password(&db, &args.username, &args.password)?;
        println!(
            "Password updated for '{}'. All existing sessions were signed out.",
            args.username
        );
    }
    println!("Start or restart the agent, then sign in with the new password.");
    Ok(())
}
