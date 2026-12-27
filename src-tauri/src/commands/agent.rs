use crate::agent::client::{self, CtfAgentRequest, CtfAgentResponse};
use crate::agent::storage::{AgentSettingsStatus, AgentSettingsStore};
use crate::AppState;
use tauri::State;

#[tauri::command]
pub fn get_agent_settings(state: State<'_, AppState>) -> Result<AgentSettingsStatus, String> {
    let store = AgentSettingsStore::default_store(state.config.agent.clone())
        .map_err(|err| err.to_string())?;
    store.get_status().map_err(|err| err.to_string())
}

#[tauri::command]
pub fn save_agent_settings(
    base_url: String,
    model: String,
    api_key: Option<String>,
    state: State<'_, AppState>,
) -> Result<AgentSettingsStatus, String> {
    let store = AgentSettingsStore::default_store(state.config.agent.clone())
        .map_err(|err| err.to_string())?;
    store
        .save_settings(&base_url, &model, api_key.as_deref())
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn delete_agent_api_key(state: State<'_, AppState>) -> Result<AgentSettingsStatus, String> {
    let store = AgentSettingsStore::default_store(state.config.agent.clone())
        .map_err(|err| err.to_string())?;
    store.delete_api_key().map_err(|err| err.to_string())
}

#[tauri::command]
pub fn reset_agent_settings(state: State<'_, AppState>) -> Result<AgentSettingsStatus, String> {
    let store = AgentSettingsStore::default_store(state.config.agent.clone())
        .map_err(|err| err.to_string())?;
    store.reset_settings().map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn ask_ctf_agent(
    request: CtfAgentRequest,
    state: State<'_, AppState>,
) -> Result<CtfAgentResponse, String> {
    let store = AgentSettingsStore::default_store(state.config.agent.clone())
        .map_err(|err| err.to_string())?;
    let credentials = store
        .load_runtime_credentials()
        .map_err(|err| err.to_string())?;

    client::ask_ctf_agent(
        &state.http_client,
        &credentials,
        &request,
        state.config.agent.timeout_ms,
        state.config.agent.max_context_chars,
    )
    .await
    .map_err(|err| err.to_string())
}
