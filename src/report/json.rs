//! JSON 输出。字段名与任务书给的结构一致。

use crate::report::types::Report;

pub fn render(report: &Report) -> anyhow::Result<String> {
    let mut s = serde_json::to_string_pretty(report)?;
    s.push('\n');
    Ok(s)
}
