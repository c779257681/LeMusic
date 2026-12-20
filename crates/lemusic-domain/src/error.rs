use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, Clone, Serialize, Deserialize)]
#[serde(tag = "code", content = "message")]
pub enum DomainError {
    #[error("网络请求失败: {0}")]
    Network(String),

    #[error("触发平台风控限流 ({code}): {message}")]
    RateLimited { code: i64, message: String },

    #[error("认证失败或登录已过期: {0}")]
    AuthRequired(String),

    #[error("未找到资源: {0}")]
    NotFound(String),

    #[error("音频解码或播放错误: {0}")]
    Audio(String),

    #[error("本地存储错误: {0}")]
    Storage(String),

    #[error("解析错误: {0}")]
    Parse(String),

    #[error("参数无效: {0}")]
    InvalidInput(String),

    #[error("平台能力错误: {0}")]
    Platform(String),

    #[error("内部错误: {0}")]
    Internal(String),
}

pub type DomainResult<T> = Result<T, DomainError>;
