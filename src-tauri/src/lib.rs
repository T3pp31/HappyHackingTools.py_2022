mod agent;
mod commands;
mod config;
mod error;
mod network;
mod utils;

use agent::client::build_agent_http_client;
use agent::storage::AgentSettingsStore;
use config::AppConfig;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Default)]
pub struct ArpSpoofRuntimeState {
    pub is_running: bool,
    pub packets_captured: u64,
    pub pcap_path: Option<String>,
    pub last_error: Option<String>,
}

pub struct AppState {
    pub config: AppConfig,
    pub http_client: reqwest::Client,
    pub agent_http_client: reqwest::Client,
    pub arp_spoof_state: Arc<Mutex<ArpSpoofRuntimeState>>,
    pub agent_store: Result<AgentSettingsStore, String>,
}

pub fn run() {
    let config = AppConfig::load().unwrap_or_default();
    let http_client = reqwest::Client::new();
    let agent_http_client = build_agent_http_client()
        .expect("failed to build redirect-disabled HTTP client for AI agent");
    let agent_store =
        AgentSettingsStore::default_store(config.agent.clone()).map_err(|err| err.to_string());
    let state = AppState {
        config,
        http_client,
        agent_http_client,
        arp_spoof_state: Arc::new(Mutex::new(ArpSpoofRuntimeState::default())),
        agent_store,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::network_info::get_network_info,
            commands::lan_scan::lan_scan,
            commands::port_scan::port_scan,
            commands::arp_spoof::start_arp_spoof,
            commands::arp_spoof::stop_arp_spoof,
            commands::arp_spoof::get_arp_spoof_status,
            commands::binary::read_binary_file,
            commands::ctf::write_ctf_writeup,
            commands::agent::get_agent_settings,
            commands::agent::save_agent_settings,
            commands::agent::delete_agent_api_key,
            commands::agent::reset_agent_settings,
            commands::agent::ask_ctf_agent,
            commands::npcap::check_npcap,
            commands::web_check::web_check,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
