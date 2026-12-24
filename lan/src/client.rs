use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use ureq::Agent;

use crate::cipher::{Body, seal};
use crate::state::Request;
use crate::{Error, Fields};

const TIMEOUT_OF_A_PHASE: Duration = Duration::from_secs(3);
const LONGEST_ANSWER: u64 = 64 * 1024;

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    let config = Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_idle_connections(0)
        .timeout_connect(Some(TIMEOUT_OF_A_PHASE))
        .timeout_send_request(Some(TIMEOUT_OF_A_PHASE))
        .timeout_send_body(Some(TIMEOUT_OF_A_PHASE))
        .timeout_recv_response(Some(TIMEOUT_OF_A_PHASE))
        .timeout_recv_body(Some(TIMEOUT_OF_A_PHASE))
        .build();
    config.new_agent()
});

pub(crate) fn send(address: &str, id: &str, key: Option<&str>, wanted: &Request) -> Result<Option<Fields>, Error> {
    let mut request = json!({"sequence": sequence(), "deviceid": id, "selfApikey": "123"});
    match key {
        Some(key) => {
            let sealed = seal(&wanted.data, key);
            request["encrypt"] = true.into();
            request["iv"] = sealed.iv.into();
            request["data"] = sealed.data.into();
        }
        None => request["data"] = Value::Object(wanted.data.clone()),
    }

    let mut response = AGENT
        .post(format!("http://{address}/zeroconf/{}", wanted.command))
        .header("Content-Type", "application/json")
        .header("Connection", "close")
        .send(request.to_string())
        .map_err(|error| Error::Unreachable(error.to_string()))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(Error::NoAnswer(status));
    }
    let answer = response.body_mut().with_config().limit(LONGEST_ANSWER).read_to_string().map_err(|_| Error::NoAnswer(status))?;
    read(&serde_json::from_str(&answer).map_err(|_| Error::NoAnswer(status))?, key)
}

fn sequence() -> String {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis().to_string()
}

fn read(answer: &Value, key: Option<&str>) -> Result<Option<Fields>, Error> {
    match answer["error"].as_i64() {
        Some(0) => {}
        Some(code) => return Err(Error::Refused(code)),
        None => return Err(Error::Unreadable),
    }
    let body = match (&answer["data"], &answer["iv"]) {
        (Value::String(data), Value::String(iv)) if !data.is_empty() => Body::Encrypted { data: data.clone(), iv: iv.clone() },
        (Value::Object(data), _) if !data.is_empty() => Body::Plain(answer["data"].clone()),
        _ => return Ok(None),
    };
    body.open(key).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_acknowledgement_carries_no_state() {
        assert_eq!(read(&json!({"seq": 208100, "sequence": "1791272345168", "error": 0}), Some("key")), Ok(None));
    }

    #[test]
    fn an_answer_with_data_carries_the_state() {
        let state = read(&json!({"seq": 2, "error": 0, "data": {"switch": "on"}}), None).unwrap().unwrap();
        assert_eq!(state["switch"], "on");
    }

    #[test]
    fn an_error_code_is_a_refusal() {
        assert_eq!(read(&json!({"seq": 2, "error": 422}), None), Err(Error::Refused(422)));
        assert_eq!(read(&json!({}), None), Err(Error::Unreadable));
    }
}
