use crate::agent::client::{self, CtfAgentRequest, CtfAgentResponse};
use crate::agent::storage::{AgentSettingsStatus, AgentSettingsStore};
use crate::error::AppError;
use crate::AppState;
use tauri::State;

fn get_store<'a>(state: &'a State<'_, AppState>) -> Result<&'a AgentSettingsStore, String> {
    state.agent_store.as_ref().map_err(Clone::clone)
}

#[tauri::command]
pub fn get_agent_settings(state: State<'_, AppState>) -> Result<AgentSettingsStatus, String> {
    get_store(&state)?
        .get_status()
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn save_agent_settings(
    base_url: String,
    model: String,
    api_key: Option<String>,
    state: State<'_, AppState>,
) -> Result<AgentSettingsStatus, String> {
    get_store(&state)?
        .save_settings(&base_url, &model, api_key.as_deref())
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn delete_agent_api_key(state: State<'_, AppState>) -> Result<AgentSettingsStatus, String> {
    get_store(&state)?
        .delete_api_key()
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn reset_agent_settings(state: State<'_, AppState>) -> Result<AgentSettingsStatus, String> {
    get_store(&state)?
        .reset_settings()
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn ask_ctf_agent(
    request: CtfAgentRequest,
    state: State<'_, AppState>,
) -> Result<CtfAgentResponse, String> {
    if request
        .expected_base_url
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        return Err(AppError::Agent(format!(
            "[{}] 送信先エンドポイントが指定されていないためリクエストを拒否しました。設定を再読み込みしてください。",
            client::ENDPOINT_MISMATCH_ERROR_CODE
        ))
        .to_string());
    }

    let credentials = get_store(&state)?
        .load_runtime_credentials()
        .map_err(|err| err.to_string())?;

    client::ask_ctf_agent(
        &state.agent_http_client,
        &credentials,
        &request,
        state.config.agent.timeout_ms,
        state.config.agent.max_context_chars,
    )
    .await
    .map_err(|err| err.to_string())
}
