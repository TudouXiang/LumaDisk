//! Boundary between the UI and the stateless advice client. No access to
//! file content or paths is required. Only this host manages credentials.
use crate::session::{Reply, Session, explain};
use lumadisk_advisor::{Advisor, Exchange, endpoint, validate_key, validate_model};
use lumadisk_core::{Id, Index};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tauri::State;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

const MAX_FILES: usize = 12;

#[derive(Clone, Default)]
struct Profile {
    url: String,
    model: String,
    key: Zeroizing<String>,
    saved: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    url: String,
    model: String,
    has_key: bool,
    saved: bool,
}
impl Profile {
    fn public(&self) -> Settings {
        Settings {
            url: self.url.clone(),
            model: self.model.clone(),
            has_key: !self.key.is_empty(),
            saved: self.saved,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Connection {
    url: String,
    model: String,
    key: Option<String>,
    remember: bool,
    restore: bool,
    remove_saved: bool,
}

const KEY_ERROR: &str = "系统凭据库无法访问。请解锁凭据库，或改用仅本次运行的密钥。";
fn vault() -> Reply<keyring::Entry> {
    keyring::Entry::new("io.github.tudouxiang.lumadisk", "advice-api").map_err(|_| KEY_ERROR.into())
}
fn remove_secret() -> Reply<()> {
    match vault()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(KEY_ERROR.into()),
    }
}
fn load_secret(url: &str) -> Reply<Zeroizing<String>> {
    let stored = Zeroizing::new(vault()?.get_password().map_err(|e| match e {
        keyring::Error::NoEntry => "找不到保存的密钥，请重新填写",
        _ => KEY_ERROR,
    })?);
    let (bound, key) = stored.split_once('\n').ok_or("无法读取密钥，请重新设置")?;
    if url != bound {
        return Err("接口地址已变化，请重新输入密钥".into());
    }
    Ok(Zeroizing::new(key.to_string()))
}
fn configure(old: &Profile, c: Connection) -> Reply<Profile> {
    let key = c.key.map(Zeroizing::new);
    let url = endpoint(&c.url)?.to_string();
    let model = validate_model(&c.model)?.to_owned();
    let key = match key {
        Some(key) => key,
        None if c.restore => load_secret(&url)?,
        None if old.url == url => old.key.clone(),
        None if old.key.is_empty() => Zeroizing::new(String::new()),
        None => return Err("接口地址已变化，请重新输入密钥或选择不使用密钥".into()),
    };
    validate_key(&key)?;
    let saved = c.remember && !key.is_empty();
    if saved && !c.restore {
        let secret = Zeroizing::new(format!("{url}\n{}", key.as_str()));
        vault()?.set_password(&secret).map_err(|_| KEY_ERROR)?;
    } else if !saved && (old.saved || c.remove_saved) {
        remove_secret()?;
    }
    Ok(Profile {
        url,
        model,
        key,
        saved,
    })
}

#[derive(Default)]
pub struct Assistant {
    client: Advisor,
    profile: Arc<Mutex<Profile>>,
    active: Mutex<Option<(u64, oneshot::Sender<()>)>>,
}
#[tauri::command]
pub async fn ai_configure(state: State<'_, Assistant>, connection: Connection) -> Reply<Settings> {
    let profile = state.profile.clone();
    crate::worker(move || {
        let mut current = profile.lock().map_err(|_| KEY_ERROR)?;
        *current = configure(&current, connection)?;
        Ok(current.public())
    })
    .await
}
#[tauri::command]
pub async fn ai_forget(state: State<'_, Assistant>, saved: bool) -> Reply<()> {
    let profile = state.profile.clone();
    crate::worker(move || {
        let mut current = profile.lock().map_err(|_| KEY_ERROR)?;
        let clear = saved || current.saved;
        *current = Profile::default();
        if clear {
            remove_secret()?;
        }
        Ok(())
    })
    .await
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scope {
    generation: Option<u64>,
    ids: Vec<Id>,
    names: bool,
    summary: bool,
    group: Option<usize>,
}

fn safe_label(name: &str) -> String {
    name.chars()
        .take(160)
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                '�'
            } else {
                c
            }
        })
        .collect()
}
fn metadata(
    index: &Index,
    ids: &[Id],
    names: bool,
    scanned_at: u64,
) -> Reply<Vec<serde_json::Value>> {
    // Prefer rounded relative times to exact timestamps. Keep the reference
    // fixed for the snapshot so preview and send always agree across midnight.
    let days = |time| (time != 0 && time <= scanned_at).then(|| (scanned_at - time) / 86_400);
    if ids.len() > MAX_FILES {
        return Err(format!("一次最多提供 {MAX_FILES} 项"));
    }
    ids.iter().enumerate().map(|(n,&id)| {
        let e=index.get(id).map_err(explain)?;
        let mut item=json!({
            "序号":n+1,"类型":if e.is_dir(){"目录"}else{"文件"},
            "逻辑字节":e.size,"分配字节":e.allocated,"扫描时距上次修改天数":days(e.modified()),
            "扫描时距上次访问天数":days(e.accessed()),"保护原因":e.lock_reason(),"扫描不完整":e.incomplete()
        });
        if e.is_dir() {item["直接子项"]=json!(e.child_count());}
        // A scan root can be a drive letter or UNC path. Never serialize it.
        if names && !e.is_root() {
            let name=index.name(id).to_string_lossy();
            if !name.contains(['/', '\\']) {item["名称"]=json!(safe_label(&name));}
        }
        Ok(item)
    }).collect()
}
fn context(session: &Session, scope: &Scope) -> Reply<String> {
    if scope.ids.is_empty() && !scope.summary {
        return Ok(String::new());
    }
    let generation = scope.generation.ok_or("请先扫描或切换为仅提问")?;
    let snap = session.snapshot(generation)?;
    let index = &snap.index;
    let mut data = json!({});
    if scope.summary {
        let base = index.get(index.home()).map_err(explain)?;
        data["扫描汇总"] = json!({"文件数":index.stats.files,"目录数":index.stats.folders,
            "逻辑字节":base.size,"分配字节":base.allocated,"跳过":index.stats.skipped,"错误":index.stats.errors});
        if let Ok((_, duplicates)) = session.matched(generation) {
            data["内容比对"] = json!({"重复组数":duplicates.stats.groups,"多余副本数":duplicates.stats.extra_files,"副本逻辑字节":duplicates.stats.extra_bytes});
        }
    }
    if let Some(position) = scope.group {
        let (_, duplicates) = session.matched(generation)?;
        let g = duplicates
            .groups
            .get(position)
            .ok_or("查重结果已更新，请重新选择")?;
        if scope.ids.len() > MAX_FILES
            || scope.ids.len() < 2
            || !scope.ids.iter().all(|id| g.files.contains(id))
        {
            return Err("查重结果已更新，请重新选择".into());
        }
        data["内容比对"] = json!({"下列项目内容相同":true,"该组共计":g.files.len(),"多余副本逻辑字节":g.extra_bytes()});
    }
    if !scope.ids.is_empty() {
        data["项目"] = json!(metadata(index, &scope.ids, scope.names, snap.scanned_at)?);
    }
    serde_json::to_string_pretty(&data).map_err(explain)
}
#[tauri::command]
pub fn ai_preview(session: State<'_, Session>, scope: Scope) -> Reply<String> {
    context(&session, &scope)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Question {
    id: u64,
    question: String,
    scope: Scope,
    preview: String,
    history: Vec<Exchange>,
    url: String,
    model: String,
}
#[tauri::command]
pub async fn ai_ask(
    state: State<'_, Assistant>,
    session: State<'_, Session>,
    request: Question,
) -> Reply<String> {
    let data = context(&session, &request.scope)?;
    if data != request.preview {
        return Err("扫描信息已更新，请重新预览后提问".into());
    }
    let profile = state
        .profile
        .try_lock()
        .map_err(|_| "请稍候，正在配置连接")?
        .clone();
    if profile.url.is_empty() || profile.url != request.url || profile.model != request.model {
        return Err("请先确认接口和模型设置".into());
    }
    let (tx, rx) = oneshot::channel();
    {
        let mut active = state.active.lock().unwrap();
        if active.is_some() {
            return Err("已有问题正在等待回答".into());
        }
        *active = Some((request.id, tx));
    }
    let result = tokio::select! {
        reply=state.client.ask(&profile.url,&profile.model,&profile.key,&request.question,&data,&request.history)=>reply,
        _=rx=>Err("已停止等待回答".into()),
    };
    let mut active = state.active.lock().unwrap();
    if active.as_ref().is_some_and(|(id, _)| *id == request.id) {
        *active = None;
    }
    result
}
#[tauri::command]
pub fn ai_stop(state: State<'_, Assistant>, id: u64) {
    let mut active = state.active.lock().unwrap();
    if active.as_ref().is_some_and(|(pending, _)| *pending == id)
        && let Some((_, tx)) = active.take()
    {
        let _ = tx.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_context_is_bounded_and_never_contains_paths_or_content() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("private.txt"), b"SECRET DATA").unwrap();
        let index =
            lumadisk_core::scan(&[tmp.path()], &Default::default(), &Default::default()).unwrap();
        let id = index
            .entry(index.home())
            .unwrap()
            .children()
            .next()
            .unwrap();
        let now = lumadisk_core::now_seconds();
        let hidden = metadata(&index, &[id], false, now).unwrap();
        assert_eq!(hidden[0]["扫描时距上次修改天数"], 0);
        assert!(!hidden[0].to_string().contains("private"));
        let visible = metadata(&index, &[index.home(), id], true, now).unwrap();
        assert!(visible[0].get("名称").is_none());
        assert_eq!(visible[1]["名称"], "private.txt");
        assert!(!visible[1].to_string().contains("SECRET DATA"));
        assert!(!visible[1].to_string().contains("path"));
        assert!(metadata(&index, &[id; MAX_FILES + 1], true, now).is_err());
    }
    #[test]
    fn switching_provider_never_forwards_an_existing_key() {
        let old = Profile {
            url: "https://first.test/v1/chat/completions".into(),
            model: "test".into(),
            key: Zeroizing::new("test-key".into()),
            saved: false,
        };
        let make = |url: &str| Connection {
            url: url.into(),
            model: "other".into(),
            key: None,
            remember: false,
            restore: false,
            remove_saved: false,
        };
        assert!(configure(&old, make("https://second.test/v1")).is_err());
        let new = configure(&old, make("https://first.test/v1")).unwrap();
        assert_eq!(new.key.as_str(), "test-key");
        assert!(
            !serde_json::to_string(&new.public())
                .unwrap()
                .contains("test-key")
        );
    }
}
