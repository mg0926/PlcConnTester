//! Single-writer control lease manager (`OPS-LEASE`).
//!
//! Guarantees that at most one client holds control authority at any instant.
//! Expiry is evaluated exclusively against a monotonic `Instant` clock, and
//! every rejected control attempt is recorded before any PLC I/O can occur.

use crate::engine::unix_ms;
use serde::{Deserialize, Serialize};
use std::{
    collections::{hash_map::RandomState, VecDeque},
    hash::BuildHasher,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use thiserror::Error;

pub const DEFAULT_TTL_MS: u64 = 15_000;
pub const MIN_TTL_MS: u64 = 200;
pub const MAX_TTL_MS: u64 = 60_000;
const AUDIT_LIMIT: usize = 64;

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

fn generate_token(epoch: u64) -> String {
    let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    let now = unix_ms();
    let h1 = RandomState::new().hash_one((epoch, seq, now, 0x9E37_79B9_7F4A_7C15_u64));
    let h2 = RandomState::new().hash_one((seq, now, epoch, 0xBF58_476D_1CE4_E5B9_u64));
    format!("{epoch:08x}-{h1:016x}{h2:016x}")
}

fn valid_client_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn validate_ttl(ttl_ms: Option<u64>) -> Result<u64, LeaseError> {
    let ttl = ttl_ms.unwrap_or(DEFAULT_TTL_MS);
    if !(MIN_TTL_MS..=MAX_TTL_MS).contains(&ttl) {
        return Err(LeaseError::InvalidInput(format!(
            "제어권 TTL은 {MIN_TTL_MS}~{MAX_TTL_MS}ms 범위여야 합니다."
        )));
    }
    Ok(ttl)
}

#[derive(Debug, Clone, Serialize)]
pub struct LeaseEvent {
    pub at_ms: u64,
    pub epoch: u64,
    pub kind: String,
    pub actor: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LeaseStatus {
    pub active: bool,
    pub holder_id: Option<String>,
    pub holder_name: Option<String>,
    pub host_type: Option<String>,
    pub acquired_at_ms: Option<u64>,
    pub expires_at_ms: Option<u64>,
    pub ttl_ms: u64,
    pub remaining_ms: u64,
    pub epoch: u64,
    pub recent_events: Vec<LeaseEvent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LeaseGrant {
    pub token: String,
    pub status: LeaseStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct TakeoverGrant {
    pub token: String,
    pub previous_holder: Option<String>,
    pub status: LeaseStatus,
}

#[derive(Debug, Deserialize)]
pub struct AcquireRequest {
    pub client_id: String,
    #[serde(default)]
    pub client_name: Option<String>,
    #[serde(default)]
    pub host_type: Option<String>,
    #[serde(default)]
    pub ttl_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct RenewRequest {
    pub client_id: String,
    pub token: String,
    #[serde(default)]
    pub ttl_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ReleaseRequest {
    pub client_id: String,
    pub token: String,
}

#[derive(Debug, Deserialize)]
pub struct TakeoverRequest {
    pub client_id: String,
    #[serde(default)]
    pub client_name: Option<String>,
    #[serde(default)]
    pub host_type: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub admin_key: Option<String>,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub ttl_ms: Option<u64>,
}

#[derive(Debug, Error)]
pub enum LeaseError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("다른 클라이언트가 제어권을 보유 중입니다.")]
    Locked { holder: Box<LeaseStatus> },
    #[error("유효한 제어권(Lease)이 없습니다. 먼저 제어권을 획득하세요.")]
    Required {
        expired: bool,
        holder: Box<LeaseStatus>,
    },
    #[error("{message}")]
    Forbidden {
        message: String,
        holder: Box<LeaseStatus>,
    },
}

struct ActiveLease {
    holder_id: String,
    holder_name: String,
    host_type: String,
    token: String,
    acquired_at_ms: u64,
    expires_at_ms: u64,
    ttl_ms: u64,
    expires_at: Instant,
}

struct State {
    active: Option<ActiveLease>,
    epoch: u64,
    events: VecDeque<LeaseEvent>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            active: None,
            epoch: 0,
            events: VecDeque::with_capacity(AUDIT_LIMIT),
        }
    }
}

impl State {
    fn push_event(&mut self, kind: &str, actor: &str, detail: String) {
        if self.events.len() == AUDIT_LIMIT {
            self.events.pop_front();
        }
        self.events.push_back(LeaseEvent {
            at_ms: unix_ms(),
            epoch: self.epoch,
            kind: kind.to_owned(),
            actor: actor.to_owned(),
            detail,
        });
    }

    fn prune_expired(&mut self, now: Instant) {
        let expired_holder = match &self.active {
            Some(lease) if now >= lease.expires_at => Some(lease.holder_id.clone()),
            _ => None,
        };
        if let Some(holder_id) = expired_holder {
            self.active = None;
            tracing::info!(holder_id = %holder_id, epoch = self.epoch, "제어권 TTL 만료");
            self.push_event("expired", &holder_id, "TTL 만료로 제어권 자동 해제".into());
        }
    }

    fn status(&self, now: Instant) -> LeaseStatus {
        let recent_events = self.events.iter().cloned().collect();
        match &self.active {
            Some(lease) => {
                let remaining_ms = lease
                    .expires_at
                    .saturating_duration_since(now)
                    .as_millis()
                    .try_into()
                    .unwrap_or(u64::MAX);
                LeaseStatus {
                    active: true,
                    holder_id: Some(lease.holder_id.clone()),
                    holder_name: Some(lease.holder_name.clone()),
                    host_type: Some(lease.host_type.clone()),
                    acquired_at_ms: Some(lease.acquired_at_ms),
                    expires_at_ms: Some(lease.expires_at_ms),
                    ttl_ms: lease.ttl_ms,
                    remaining_ms,
                    epoch: self.epoch,
                    recent_events,
                }
            }
            None => LeaseStatus {
                active: false,
                holder_id: None,
                holder_name: None,
                host_type: None,
                acquired_at_ms: None,
                expires_at_ms: None,
                ttl_ms: DEFAULT_TTL_MS,
                remaining_ms: 0,
                epoch: self.epoch,
                recent_events,
            },
        }
    }
}

#[derive(Clone, Default)]
pub struct LeaseManager(Arc<Mutex<State>>);

impl LeaseManager {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn is_active(&self) -> bool {
        let mut st = self.lock();
        let now = Instant::now();
        st.prune_expired(now);
        st.active.is_some()
    }

    pub fn status(&self) -> LeaseStatus {
        let mut st = self.lock();
        let now = Instant::now();
        st.prune_expired(now);
        st.status(now)
    }

    pub fn acquire(&self, req: AcquireRequest) -> Result<LeaseGrant, LeaseError> {
        if !valid_client_id(&req.client_id) {
            return Err(LeaseError::InvalidInput(
                "client_id는 영문·숫자·'-', '_', '.', ':' 조합 1~64자여야 합니다.".into(),
            ));
        }
        let ttl_ms = validate_ttl(req.ttl_ms)?;

        let mut st = self.lock();
        let now = Instant::now();
        st.prune_expired(now);

        if let Some(existing) = &st.active {
            let holder = st.status(now);
            let existing_id = existing.holder_id.clone();
            tracing::warn!(
                requester = %req.client_id,
                holder = %existing_id,
                "제어권 획득 경합 거절"
            );
            st.push_event(
                "acquire_rejected",
                &req.client_id,
                format!("이미 '{existing_id}'가 제어권을 보유 중"),
            );
            return Err(LeaseError::Locked {
                holder: Box::new(holder),
            });
        }

        st.epoch = st.epoch.saturating_add(1);
        let token = generate_token(st.epoch);
        let now_ms = unix_ms();
        let holder_name = req
            .client_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| req.client_id.clone());
        let host_type = req
            .host_type
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "unknown".into());

        st.active = Some(ActiveLease {
            holder_id: req.client_id.clone(),
            holder_name: holder_name.clone(),
            host_type: host_type.clone(),
            token: token.clone(),
            acquired_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
            ttl_ms,
            expires_at: now + Duration::from_millis(ttl_ms),
        });
        st.push_event(
            "acquired",
            &req.client_id,
            format!("제어권 획득 ({host_type}, TTL {ttl_ms}ms)"),
        );
        tracing::info!(
            holder = %req.client_id,
            host_type = %host_type,
            epoch = st.epoch,
            ttl_ms,
            "제어권 획득"
        );
        Ok(LeaseGrant {
            token,
            status: st.status(now),
        })
    }

    pub fn renew(&self, req: RenewRequest) -> Result<LeaseGrant, LeaseError> {
        let mut st = self.lock();
        let now = Instant::now();
        st.prune_expired(now);

        let ttl_override = match req.ttl_ms {
            Some(v) => Some(validate_ttl(Some(v))?),
            None => None,
        };

        let Some(existing) = st.active.as_mut() else {
            let holder = st.status(now);
            st.push_event("renew_rejected", &req.client_id, "만료된 제어권 갱신 시도".into());
            return Err(LeaseError::Required {
                expired: true,
                holder: Box::new(holder),
            });
        };

        if existing.holder_id != req.client_id || existing.token != req.token {
            let holder = st.status(now);
            st.push_event(
                "renew_rejected",
                &req.client_id,
                "비소유 또는 토큰 불일치 갱신 거절".into(),
            );
            return Err(LeaseError::Locked {
                holder: Box::new(holder),
            });
        }

        let ttl_ms = ttl_override.unwrap_or(existing.ttl_ms);
        let now_ms = unix_ms();
        existing.ttl_ms = ttl_ms;
        existing.expires_at = now + Duration::from_millis(ttl_ms);
        existing.expires_at_ms = now_ms.saturating_add(ttl_ms);
        let token = existing.token.clone();

        Ok(LeaseGrant {
            token,
            status: st.status(now),
        })
    }

    pub fn release(&self, req: ReleaseRequest) -> Result<LeaseStatus, LeaseError> {
        let mut st = self.lock();
        let now = Instant::now();
        st.prune_expired(now);

        let Some(existing) = &st.active else {
            let holder = st.status(now);
            return Err(LeaseError::Required {
                expired: true,
                holder: Box::new(holder),
            });
        };

        if existing.holder_id != req.client_id || existing.token != req.token {
            let holder = st.status(now);
            st.push_event(
                "release_rejected",
                &req.client_id,
                "비소유 클라이언트 반납 시도 거절".into(),
            );
            return Err(LeaseError::Locked {
                holder: Box::new(holder),
            });
        }

        st.active = None;
        st.push_event("released", &req.client_id, "제어권 정상 반납".into());
        tracing::info!(holder = %req.client_id, epoch = st.epoch, "제어권 반납");
        Ok(st.status(now))
    }

    pub fn takeover(&self, req: TakeoverRequest) -> Result<TakeoverGrant, LeaseError> {
        if !valid_client_id(&req.client_id) {
            return Err(LeaseError::InvalidInput(
                "client_id는 영문·숫자·'-', '_', '.', ':' 조합 1~64자여야 합니다.".into(),
            ));
        }
        let ttl_ms = validate_ttl(req.ttl_ms)?;

        let mut st = self.lock();
        let now = Instant::now();
        st.prune_expired(now);

        if !req.force {
            let holder = st.status(now);
            return Err(LeaseError::Forbidden {
                message: "관리자 강제 인계에는 force=true 확인이 필요합니다.".into(),
                holder: Box::new(holder),
            });
        }

        if let Ok(expected_key) = std::env::var("PLC_TESTER_ADMIN_KEY") {
            if !expected_key.is_empty() && req.admin_key.as_deref() != Some(expected_key.as_str()) {
                let holder = st.status(now);
                st.push_event(
                    "takeover_rejected",
                    &req.client_id,
                    "관리자 인계 키 불일치".into(),
                );
                return Err(LeaseError::Forbidden {
                    message: "관리자 인계 키가 일치하지 않습니다.".into(),
                    holder: Box::new(holder),
                });
            }
        }

        let previous_holder = st.active.as_ref().map(|l| l.holder_id.clone());
        st.epoch = st.epoch.saturating_add(1);
        let token = generate_token(st.epoch);
        let now_ms = unix_ms();
        let holder_name = req
            .client_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| req.client_id.clone());
        let host_type = req
            .host_type
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "admin".into());
        let reason = req
            .reason
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "관리자 강제 인계".into());

        st.active = Some(ActiveLease {
            holder_id: req.client_id.clone(),
            holder_name,
            host_type: host_type.clone(),
            token: token.clone(),
            acquired_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
            ttl_ms,
            expires_at: now + Duration::from_millis(ttl_ms),
        });
        st.push_event(
            "takeover",
            &req.client_id,
            format!(
                "강제 인계 (이전 보유자: {}, 사유: {reason})",
                previous_holder.as_deref().unwrap_or("없음")
            ),
        );
        tracing::warn!(
            new_holder = %req.client_id,
            previous_holder = ?previous_holder,
            epoch = st.epoch,
            reason = %reason,
            "관리자 제어권 강제 인계"
        );

        Ok(TakeoverGrant {
            token,
            previous_holder,
            status: st.status(now),
        })
    }

    /// Gate every state-mutating PLC control endpoint before any device I/O.
    pub fn verify_control(
        &self,
        token: Option<&str>,
        actor_hint: Option<&str>,
        action: &str,
    ) -> Result<String, LeaseError> {
        let mut st = self.lock();
        let now = Instant::now();
        st.prune_expired(now);

        let actor = actor_hint.unwrap_or("anonymous");
        match (&st.active, token) {
            (Some(lease), Some(tok)) if lease.token == tok => Ok(lease.holder_id.clone()),
            (Some(lease), _) => {
                let current = lease.holder_id.clone();
                let holder = st.status(now);
                tracing::warn!(
                    actor = %actor,
                    holder = %current,
                    action = %action,
                    "비소유 제어 요청 차단"
                );
                st.push_event(
                    "control_rejected",
                    actor,
                    format!("{action} 거절: 현재 제어권은 '{current}'가 보유"),
                );
                Err(LeaseError::Locked {
                    holder: Box::new(holder),
                })
            }
            (None, provided) => {
                let expired = provided.is_some();
                let holder = st.status(now);
                tracing::warn!(
                    actor = %actor,
                    action = %action,
                    expired,
                    "제어권 미보유/만료 요청 차단"
                );
                st.push_event(
                    "control_rejected",
                    actor,
                    format!(
                        "{action} 거절: {}",
                        if expired {
                            "만료 또는 무효화된 제어권 토큰"
                        } else {
                            "제어권 미보유"
                        }
                    ),
                );
                Err(LeaseError::Required {
                    expired,
                    holder: Box::new(holder),
                })
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn single_writer_conflict_expiry_and_takeover() {
        let mgr = LeaseManager::default();

        // Control without lease is rejected with Required.
        assert!(matches!(
            mgr.verify_control(None, Some("client-a"), "poll/start"),
            Err(LeaseError::Required { expired: false, .. })
        ));

        let grant_a = mgr
            .acquire(AcquireRequest {
                client_id: "web-1".into(),
                client_name: Some("웹 운영자".into()),
                host_type: Some("browser".into()),
                ttl_ms: Some(250),
            })
            .unwrap();
        assert_eq!(grant_a.status.epoch, 1);
        assert!(mgr.verify_control(Some(&grant_a.token), Some("web-1"), "poll/start").is_ok());

        // Second client cannot acquire while web-1 holds it.
        assert!(matches!(
            mgr.acquire(AcquireRequest {
                client_id: "tauri-1".into(),
                client_name: None,
                host_type: Some("tauri".into()),
                ttl_ms: Some(1000),
            }),
            Err(LeaseError::Locked { .. })
        ));

        // Wrong token is rejected with Locked + holder info.
        let err = mgr
            .verify_control(Some("bad-token"), Some("tauri-1"), "poll/stop")
            .unwrap_err();
        assert!(matches!(err, LeaseError::Locked { ref holder } if holder.holder_id.as_deref() == Some("web-1")));

        // Takeover immediately invalidates web-1's token and bumps epoch.
        let takeover = mgr
            .takeover(TakeoverRequest {
                client_id: "admin-1".into(),
                client_name: Some("관리자".into()),
                host_type: Some("tauri".into()),
                reason: Some("긴급 조치".into()),
                admin_key: None,
                force: true,
                ttl_ms: Some(250),
            })
            .unwrap();
        assert_eq!(takeover.previous_holder.as_deref(), Some("web-1"));
        assert_eq!(takeover.status.epoch, 2);
        assert!(matches!(
            mgr.verify_control(Some(&grant_a.token), Some("web-1"), "poll/stop"),
            Err(LeaseError::Locked { .. })
        ));
        assert!(mgr
            .verify_control(Some(&takeover.token), Some("admin-1"), "poll/stop")
            .is_ok());

        // Wait for TTL expiry.
        std::thread::sleep(Duration::from_millis(300));
        assert!(!mgr.is_active());
        assert!(matches!(
            mgr.verify_control(Some(&takeover.token), Some("admin-1"), "poll/start"),
            Err(LeaseError::Required { expired: true, .. })
        ));

        // Now another client can acquire cleanly.
        let grant_b = mgr
            .acquire(AcquireRequest {
                client_id: "tauri-1".into(),
                client_name: None,
                host_type: Some("tauri".into()),
                ttl_ms: Some(2000),
            })
            .unwrap();
        assert_eq!(grant_b.status.epoch, 3);
        let after = mgr
            .release(ReleaseRequest {
                client_id: "tauri-1".into(),
                token: grant_b.token,
            })
            .unwrap();
        assert!(!after.active);
    }
}
