//! 便携式主密码保险库：Argon2id 密钥派生 + AES-256-GCM 认证加密 + 内存密钥 Zeroize 清零。

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::util::now;

use super::{SecretPayload, ServerVaultStatus};

const VERIFY_TOKEN: &[u8] = b"PM-SERVER-VAULT-V1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;

#[derive(Serialize, Deserialize, Clone, Debug)]
struct KdfParams {
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        // OWASP Argon2id 推荐基准：19 MiB / 2 iterations / 1 lane
        Self {
            m_cost: 19456,
            t_cost: 2,
            p_cost: 1,
        }
    }
}

/// 运行期主密钥容器：Drop 或锁定时自动用 Zeroizing 清零内存中的 32 字节密钥。
#[derive(Default)]
pub struct VaultRuntime {
    master_key: Option<Zeroizing<[u8; KEY_LEN]>>,
}

impl VaultRuntime {
    pub fn is_unlocked(&self) -> bool {
        self.master_key.is_some()
    }

    pub fn lock(&mut self) {
        self.master_key = None;
    }

    pub fn key(&self) -> Result<&[u8; KEY_LEN], String> {
        self.master_key
            .as_deref()
            .ok_or_else(|| "服务器保险库未解锁，请先输入主密码".to_string())
    }

    pub fn set_key(&mut self, key: Zeroizing<[u8; KEY_LEN]>) {
        self.master_key = Some(key);
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    getrandom::getrandom(&mut buf).map_err(|e| format!("系统随机数生成失败：{e}"))?;
    Ok(buf)
}

fn derive_key(password: &str, salt: &[u8], kp: &KdfParams) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let params = Params::new(kp.m_cost, kp.t_cost, kp.p_cost, Some(KEY_LEN))
        .map_err(|e| format!("密钥派生参数无效：{e}"))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password.as_bytes(), salt, &mut *out)
        .map_err(|e| format!("主密码派生失败：{e}"))?;
    Ok(out)
}

pub fn encrypt_bytes(key: &[u8; KEY_LEN], plaintext: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let nonce_raw = random_bytes::<NONCE_LEN>()?;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| format!("加密初始化失败：{e}"))?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_raw), plaintext)
        .map_err(|_| "加密凭证失败".to_string())?;
    Ok((nonce_raw.to_vec(), ct))
}

pub fn decrypt_bytes(key: &[u8; KEY_LEN], nonce: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    if nonce.len() != NONCE_LEN {
        return Err("加密数据格式异常（nonce 长度无效）".into());
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| format!("解密初始化失败：{e}"))?;
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| "凭证解密失败，可能主密码不匹配或数据已损坏".to_string())?;
    Ok(Zeroizing::new(pt))
}

pub fn encrypt_secret(key: &[u8; KEY_LEN], payload: &SecretPayload) -> Result<(Vec<u8>, Vec<u8>), String> {
    let json = Zeroizing::new(serde_json::to_vec(payload).map_err(|e| format!("序列化凭证失败：{e}"))?);
    encrypt_bytes(key, &json)
}

pub fn decrypt_secret(key: &[u8; KEY_LEN], nonce: &[u8], ciphertext: &[u8]) -> Result<SecretPayload, String> {
    let pt = decrypt_bytes(key, nonce, ciphertext)?;
    serde_json::from_slice(&pt).map_err(|e| format!("解析凭证数据失败：{e}"))
}

fn server_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM servers", [], |r| r.get(0)).unwrap_or(0)
}

pub fn status(conn: &Connection, rt: &VaultRuntime) -> Result<ServerVaultStatus, String> {
    let row: Option<i64> = conn
        .query_row("SELECT idle_lock_minutes FROM server_vault WHERE id = 1", [], |r| r.get(0))
        .optional()
        .map_err(|e| format!("读取保险库状态失败：{e}"))?;
    let initialized = row.is_some();
    Ok(ServerVaultStatus {
        initialized,
        unlocked: initialized && rt.is_unlocked(),
        idle_lock_minutes: row.unwrap_or(30),
        server_count: server_count(conn),
    })
}

pub fn init_vault(
    conn: &Connection,
    rt: &mut VaultRuntime,
    master_password: &str,
    idle_lock_minutes: i64,
) -> Result<ServerVaultStatus, String> {
    if master_password.chars().count() < 4 {
        return Err("主密码至少需要 4 位字符".into());
    }
    let exists: Option<i64> = conn
        .query_row("SELECT id FROM server_vault WHERE id = 1", [], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if exists.is_some() {
        return Err("保险库已初始化，请直接输入主密码解锁".into());
    }
    let kp = KdfParams::default();
    let salt = random_bytes::<SALT_LEN>()?;
    let key = derive_key(master_password, &salt, &kp)?;
    let (v_nonce, v_cipher) = encrypt_bytes(&key, VERIFY_TOKEN)?;
    let kdf_json = serde_json::to_string(&kp).map_err(|e| e.to_string())?;
    let idle = idle_lock_minutes.clamp(0, 1440);
    conn.execute(
        "INSERT INTO server_vault (id, salt, verify_nonce, verify_cipher, kdf_params, idle_lock_minutes, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)",
        params![salt.as_slice(), v_nonce, v_cipher, kdf_json, idle, now()],
    )
    .map_err(|e| format!("初始化保险库失败：{e}"))?;
    rt.set_key(key);
    status(conn, rt)
}

pub fn unlock_vault(conn: &Connection, rt: &mut VaultRuntime, master_password: &str) -> Result<ServerVaultStatus, String> {
    if master_password.is_empty() {
        return Err("请输入主密码".into());
    }
    let row: Option<(Vec<u8>, Vec<u8>, Vec<u8>, String)> = conn
        .query_row(
            "SELECT salt, verify_nonce, verify_cipher, kdf_params FROM server_vault WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| format!("读取保险库失败：{e}"))?;
    let Some((salt, v_nonce, v_cipher, kdf_json)) = row else {
        return Err("尚未设置主密码，请先初始化保险库".into());
    };
    let kp: KdfParams = serde_json::from_str(&kdf_json).unwrap_or_default();
    let key = derive_key(master_password, &salt, &kp)?;
    let token = decrypt_bytes(&key, &v_nonce, &v_cipher).map_err(|_| "主密码不正确，请重试".to_string())?;
    if token.as_slice() != VERIFY_TOKEN {
        return Err("主密码不正确，请重试".into());
    }
    rt.set_key(key);
    status(conn, rt)
}

pub fn set_idle_minutes(conn: &Connection, rt: &VaultRuntime, idle_lock_minutes: i64) -> Result<ServerVaultStatus, String> {
    let idle = idle_lock_minutes.clamp(0, 1440);
    conn.execute(
        "UPDATE server_vault SET idle_lock_minutes = ?1, updated_at = ?2 WHERE id = 1",
        params![idle, now()],
    )
    .map_err(|e| format!("更新自动锁定时间失败：{e}"))?;
    status(conn, rt)
}

pub fn change_password(
    conn: &mut Connection,
    rt: &mut VaultRuntime,
    old_password: &str,
    new_password: &str,
) -> Result<(), String> {
    if new_password.chars().count() < 4 {
        return Err("新主密码至少需要 4 位字符".into());
    }
    let row: Option<(Vec<u8>, Vec<u8>, Vec<u8>, String)> = conn
        .query_row(
            "SELECT salt, verify_nonce, verify_cipher, kdf_params FROM server_vault WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((old_salt, old_vn, old_vc, old_kdf)) = row else {
        return Err("保险库尚未初始化".into());
    };
    let kp_old: KdfParams = serde_json::from_str(&old_kdf).unwrap_or_default();
    let old_key = derive_key(old_password, &old_salt, &kp_old)?;
    let token = decrypt_bytes(&old_key, &old_vn, &old_vc).map_err(|_| "当前主密码不正确".to_string())?;
    if token.as_slice() != VERIFY_TOKEN {
        return Err("当前主密码不正确".into());
    }

    let kp_new = KdfParams::default();
    let new_salt = random_bytes::<SALT_LEN>()?;
    let new_key = derive_key(new_password, &new_salt, &kp_new)?;
    let (new_vn, new_vc) = encrypt_bytes(&new_key, VERIFY_TOKEN)?;
    let new_kdf_json = serde_json::to_string(&kp_new).map_err(|e| e.to_string())?;

    let tx = conn.transaction().map_err(|e| format!("开启事务失败：{e}"))?;
    let existing: Vec<(i64, Vec<u8>, Vec<u8>)> = {
        let mut stmt = tx
            .prepare("SELECT id, secret_nonce, secret_cipher FROM servers WHERE secret_nonce IS NOT NULL AND secret_cipher IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    for (id, sn, sc) in existing {
        let payload = decrypt_secret(&old_key, &sn, &sc)?;
        let (nn, nc) = encrypt_secret(&new_key, &payload)?;
        tx.execute(
            "UPDATE servers SET secret_nonce = ?1, secret_cipher = ?2 WHERE id = ?3",
            params![nn, nc, id],
        )
        .map_err(|e| format!("重加密服务器 #{id} 失败：{e}"))?;
    }

    tx.execute(
        "UPDATE server_vault SET salt = ?1, verify_nonce = ?2, verify_cipher = ?3, kdf_params = ?4, updated_at = ?5 WHERE id = 1",
        params![new_salt.as_slice(), new_vn, new_vc, new_kdf_json, now()],
    )
    .map_err(|e| format!("更新保险库失败：{e}"))?;
    tx.commit().map_err(|e| format!("提交重加密事务失败：{e}"))?;

    rt.set_key(new_key);
    Ok(())
}

/// 忘记主密码时重置保险库：清空加密凭据与主密码记录，保留所有服务器主机清单。
pub fn reset_vault(conn: &mut Connection, rt: &mut VaultRuntime) -> Result<ServerVaultStatus, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM server_vault", []).map_err(|e| e.to_string())?;
    tx.execute("UPDATE servers SET secret_nonce = NULL, secret_cipher = NULL", [])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    rt.lock();
    status(conn, rt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn mem_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::init(&conn).unwrap();
        conn
    }

    #[test]
    fn vault_init_unlock_wrong_password_lock_flow() {
        let conn = mem_db();
        let mut rt = VaultRuntime::default();

        let st0 = status(&conn, &rt).unwrap();
        assert!(!st0.initialized);
        assert!(!st0.unlocked);

        let st1 = init_vault(&conn, &mut rt, "pass-2026", 15).unwrap();
        assert!(st1.initialized);
        assert!(st1.unlocked);
        assert_eq!(st1.idle_lock_minutes, 15);

        rt.lock();
        assert!(!rt.is_unlocked());
        assert!(rt.key().is_err());

        let err = unlock_vault(&conn, &mut rt, "wrong-pass").unwrap_err();
        assert!(err.contains("不正确"));
        assert!(!rt.is_unlocked());

        let st2 = unlock_vault(&conn, &mut rt, "pass-2026").unwrap();
        assert!(st2.unlocked);
    }

    #[test]
    fn vault_change_password_reencrypts_servers_and_reset_preserves_hosts() {
        let mut conn = mem_db();
        let mut rt = VaultRuntime::default();
        init_vault(&conn, &mut rt, "old-master", 30).unwrap();

        let secret = SecretPayload {
            password: Some("db-secret-9988".into()),
            key_content: None,
            passphrase: None,
        };
        let (n, c) = encrypt_secret(rt.key().unwrap(), &secret).unwrap();
        conn.execute(
            "INSERT INTO servers (name, host, port, username, auth_kind, secret_nonce, secret_cipher, created_at)
             VALUES ('prod', '10.0.0.1', 22, 'root', 'password', ?1, ?2, '2026-11-26T00:00:00Z')",
            params![n, c],
        )
        .unwrap();

        change_password(&mut conn, &mut rt, "old-master", "new-master").unwrap();

        // 旧密码应失败，新密码可解出原凭据
        rt.lock();
        assert!(unlock_vault(&conn, &mut rt, "old-master").is_err());
        unlock_vault(&conn, &mut rt, "new-master").unwrap();
        let (nn, nc): (Vec<u8>, Vec<u8>) = conn
            .query_row("SELECT secret_nonce, secret_cipher FROM servers WHERE name = 'prod'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        let decoded = decrypt_secret(rt.key().unwrap(), &nn, &nc).unwrap();
        assert_eq!(decoded, secret);

        // 重置后凭据清空但服务器记录保留
        let st_reset = reset_vault(&mut conn, &mut rt).unwrap();
        assert!(!st_reset.initialized);
        assert!(!st_reset.unlocked);
        assert_eq!(st_reset.server_count, 1);
        let has_cipher: Option<Vec<u8>> = conn
            .query_row("SELECT secret_cipher FROM servers WHERE name = 'prod'", [], |r| r.get(0))
            .unwrap();
        assert!(has_cipher.is_none());
    }
}
