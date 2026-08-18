use std::fs;
use std::path::Path;

use git2::{Cred, FetchOptions, PushOptions, RemoteCallbacks, Repository, Signature};

fn cred_callbacks(token: &str) -> RemoteCallbacks<'static> {
    let token = token.to_string();
    let mut cb = RemoteCallbacks::new();
    cb.credentials(move |_url, username, _allowed| {
        Cred::userpass_plaintext(username.unwrap_or("git"), &token)
    });
    cb
}

fn ensure_origin(repo: &Repository, remote_url: &str) -> Result<(), String> {
    match repo.find_remote("origin") {
        Ok(_) => repo
            .remote_set_url("origin", remote_url)
            .map_err(|e| e.to_string()),
        Err(_) => {
            repo.remote("origin", remote_url)
                .map_err(|e| e.to_string())?;
            Ok(())
        }
    }
}

/// 提交应用数据目录并推送到远程。只快进推送，远程超前或分叉时返回明确错误。
pub fn sync(dir: &Path, remote_url: &str, token: &str) -> Result<String, String> {
    if remote_url.trim().is_empty() {
        return Err("未配置远程仓库".into());
    }
    if token.is_empty() {
        return Err("未配置访问令牌".into());
    }

    fs::write(dir.join(".gitignore"), "key.bin\n*.db-wal\n*.db-shm\n")
        .map_err(|e| e.to_string())?;

    let repo = Repository::open(dir)
        .or_else(|_| Repository::init(dir))
        .map_err(|e| e.to_string())?;

    ensure_origin(&repo, remote_url)?;

    let mut index = repo.index().map_err(|e| e.to_string())?;
    index
        .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
        .map_err(|e| e.to_string())?;
    index.write().map_err(|e| e.to_string())?;

    let sig = Signature::now("yinmo", "yinmo@local").map_err(|e| e.to_string())?;
    let tree_id = index.write_tree().map_err(|e| e.to_string())?;
    let tree = repo.find_tree(tree_id).map_err(|e| e.to_string())?;
    let parent = repo
        .head()
        .ok()
        .and_then(|h| h.target())
        .and_then(|t| repo.find_commit(t).ok());

    match &parent {
        Some(p) if p.tree_id() == tree_id => {}
        Some(p) => {
            repo.commit(Some("HEAD"), &sig, &sig, "auto sync", &tree, &[p])
                .map_err(|e| format!("提交失败: {e}"))?;
        }
        None => {
            repo.commit(Some("HEAD"), &sig, &sig, "auto sync", &tree, &[])
                .map_err(|e| format!("提交失败: {e}"))?;
        }
    }

    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()))
        .unwrap_or_else(|| "master".to_string());

    let mut fetch_opts = FetchOptions::new();
    fetch_opts.remote_callbacks(cred_callbacks(token));
    let mut origin = repo.find_remote("origin").map_err(|e| e.to_string())?;
    if let Err(e) = origin.fetch(&[branch.as_str()], Some(&mut fetch_opts), None) {
        let msg = e.message().to_string();
        if !msg.contains("couldn't find remote ref") && !msg.contains("not found") {
            return Err(format!("拉取远程失败: {e}"));
        }
    }

    if let Ok(remote_ref) = repo.find_reference(&format!("refs/remotes/origin/{branch}")) {
        if let (Ok(local), Ok(remote)) = (
            repo.head().and_then(|h| h.peel_to_commit()),
            remote_ref.peel_to_commit(),
        ) {
            if local.id() != remote.id() {
                match repo.merge_base(local.id(), remote.id()) {
                    Ok(base) if base == local.id() => {
                        return Err("远程有新提交，当前只支持向空仓库或仅本机推进的仓库推送".into());
                    }
                    Ok(base) if base == remote.id() => {}
                    Ok(_) => return Err("本地与远程已分叉，请到 GitHub 处理后再同步".into()),
                    Err(_) => {
                        return Err("无法判断与远程的关系，请确认仓库为空或仅由此应用使用".into());
                    }
                }
            }
        }
    }

    let mut push_opts = PushOptions::new();
    push_opts.remote_callbacks(cred_callbacks(token));
    let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
    let mut origin = repo.find_remote("origin").map_err(|e| e.to_string())?;
    origin
        .push(&[refspec.as_str()], Some(&mut push_opts))
        .map_err(|e| format!("推送失败: {e}"))?;

    Ok("同步完成".to_string())
}
