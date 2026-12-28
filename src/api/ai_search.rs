//! Chatwork AI Search Mode over the authenticated Chatwork web API.

use std::time::Duration;

use reqwest::{header, redirect, Client, Url};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{ApiError, ChatworkClient};

pub(super) const CREATE: &str = r"
mutation AiSearchCreateConversationMutation($input: CreateAiSecretaryConversationInput!) {
  createAiSecretaryConversation(input: $input) {
    __typename
    ... on CreateAiSecretaryConversationPayload { conversationId }
  }
}";

pub(super) const SEND: &str = r"
mutation AiSearchSendMessageMutation($input: SendAiSecretaryMessageInput!) {
  sendAiSecretaryMessage(input: $input) { __typename }
}";

pub(super) const RESULT: &str = r"
query AiSearchConversationResultQuery($conversationId: ID!) {
  node(id: $conversationId) {
    __typename
    ... on AiSecretaryConversation {
      messages(first: 0) {
        edges {
          node {
            __typename
            ... on AiSecretaryAiMessage { message }
            ... on AiSecretarySystemMessage { systemMessageType }
          }
        }
      }
    }
  }
}";

#[derive(Debug, Clone, Deserialize)]
pub struct Answer {
    pub query: String,
    pub answer: Option<String>,
    pub content: Option<Vec<AnswerBlock>>,
    pub sources: Vec<SourceRoom>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AnswerBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph {
        text: String,
    },
    List {
        ordered: bool,
        items: Vec<String>,
    },
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    #[serde(other)]
    Unsupported,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SourceRoom {
    pub room_id: String,
    pub messages: Vec<SourceMessage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SourceMessage {
    pub message_id: String,
    pub account_id: String,
    pub excerpt: String,
}

impl ChatworkClient {
    pub async fn search_with_chatwork_ai(&self, question: &str) -> Result<Answer, ApiError> {
        let question = question.trim();
        if question.is_empty() || question.encode_utf16().count() > 4096 {
            return Err(ApiError::InvalidInput(
                "Chatwork AI query must contain 1–4096 characters.".into(),
            ));
        }
        let endpoint = Url::parse(&format!("{}/graphql", self.base_url()))
            .map_err(|_| ApiError::InvalidInput("Invalid Chatwork AI endpoint.".into()))?;
        if !crate::auth_helper::is_allowed_chatwork_host(endpoint.as_str()) {
            return Err(ApiError::InvalidInput("Invalid Chatwork AI host.".into()));
        }
        if self.access_token().is_empty() {
            self.refresh_access_token().await?;
        }
        let auth = self
            .post_gateway("get_access_token.php", &[], json!({}))
            .await?;
        let token = auth["result"]["access_token"]
            .as_str()
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                ApiError::SessionExpired("Chatwork did not issue an AI Search access token.".into())
            })?;
        let origin = endpoint.origin().ascii_serialization();
        let mut headers = header::HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            sensitive_header(&format!("Bearer {token}"))?,
        );
        headers.insert("x-csrf-token", sensitive_header(&self.access_token())?);
        headers.insert(
            "chatwork-app-language",
            header::HeaderValue::from_static(self.gateway_language()),
        );
        headers.insert(
            "chatwork-app-version",
            header::HeaderValue::from_static(super::PROTOCOL_VERSION),
        );
        headers.insert(
            header::ORIGIN,
            header::HeaderValue::from_str(&origin)
                .map_err(|_| ApiError::InvalidInput("Invalid Chatwork AI origin.".into()))?,
        );
        headers.insert(
            header::REFERER,
            header::HeaderValue::from_str(&format!("{origin}/"))
                .map_err(|_| ApiError::InvalidInput("Invalid Chatwork AI referrer.".into()))?,
        );
        let http = Client::builder()
            .user_agent(crate::app::USER_AGENT)
            .cookie_provider(self.inner.jar.clone())
            .redirect(redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(15))
            .default_headers(headers)
            .build()?;
        let request = self
            .graphql_ai(
                &http,
                &endpoint,
                CREATE,
                json!({
                    "input": {
                        "context": "accounts",
                        "contextId": self.my_id().to_string(),
                        "title": search_title(question)
                    }
                }),
            )
            .await?;
        let result = &request["createAiSecretaryConversation"];
        check_mutation(result, "CreateAiSecretaryConversationPayload")?;
        let id = result["conversationId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                ApiError::Parse("Chatwork AI did not provide a conversation ID.".into())
            })?;

        let request = self
            .graphql_ai(
                &http,
                &endpoint,
                SEND,
                json!({
                    "input": {
                        "conversationId": id,
                        "message": json!({
                            "schemaVersion": "1.0", "node": {"type": "ai_search", "query": question}
                        }).to_string(),
                        "promptHint": "ai_search"
                    }
                }),
            )
            .await?;
        check_mutation(
            &request["sendAiSecretaryMessage"],
            "SendAiSecretaryMessagePayload",
        )?;

        let poll = async {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let data = self
                    .graphql_ai(&http, &endpoint, RESULT, json!({ "conversationId": id }))
                    .await?;
                if let Some(answer) = parse_result(&data)? {
                    return Ok(answer);
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(90), poll)
            .await
            .map_err(|_| {
                ApiError::Network("Chatwork AI did not finish within 90 seconds.".into())
            })?
    }

    async fn graphql_ai(
        &self,
        http: &Client,
        endpoint: &Url,
        query: &str,
        variables: Value,
    ) -> Result<Value, ApiError> {
        let response = http
            .post(endpoint.clone())
            .json(&json!({ "query": query.trim_start(), "variables": variables }))
            .send()
            .await?;
        self.check_http_status(&response)?;
        let payload: Value = response
            .json()
            .await
            .map_err(|error| ApiError::Parse(error.to_string()))?;
        if payload["errors"]
            .as_array()
            .is_some_and(|errors| !errors.is_empty())
        {
            return Err(ApiError::GatewayError {
                code: "GraphQL".into(),
                message: "Chatwork rejected the AI Search request.".into(),
            });
        }
        payload
            .get("data")
            .cloned()
            .ok_or_else(|| ApiError::Parse("Missing Chatwork AI response data.".into()))
    }
}

fn sensitive_header(value: &str) -> Result<header::HeaderValue, ApiError> {
    let mut header = header::HeaderValue::from_str(value)
        .map_err(|_| ApiError::TokenInvalid("Invalid Chatwork AI session token.".into()))?;
    header.set_sensitive(true);
    Ok(header)
}

fn search_title(question: &str) -> String {
    let mut units = 0;
    question
        .chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= 256
        })
        .collect()
}

fn check_mutation(value: &Value, success: &str) -> Result<(), ApiError> {
    let code = value["__typename"]
        .as_str()
        .ok_or_else(|| ApiError::Parse("Missing Chatwork AI operation result.".into()))?;
    if code == success {
        return Ok(());
    }
    let message = if code.ends_with("TermsNotAcceptedError") {
        "Accept the Chatwork AI terms in Chatwork before using AI Search."
    } else if code.ends_with("ProhibitedByOrganizationError")
        || code.ends_with("FeatureNotAvailableError")
    {
        "Chatwork AI Search is unavailable for this account."
    } else if code.ends_with("InsufficientPointsError") {
        "This Chatwork account has insufficient AI points."
    } else if code.ends_with("ValidationError") {
        "Chatwork AI rejected the question."
    } else {
        "Chatwork AI could not start the search."
    };
    Err(ApiError::GatewayError {
        code: code.into(),
        message: message.into(),
    })
}

fn parse_result(data: &Value) -> Result<Option<Answer>, ApiError> {
    let Some(messages) = data["node"]["messages"]["edges"].as_array() else {
        return Err(ApiError::Parse(
            "Missing Chatwork AI conversation messages.".into(),
        ));
    };
    for edge in messages.iter().rev() {
        let message = &edge["node"];
        match message["__typename"].as_str() {
            Some("AiSecretarySystemMessage") => {
                return Err(ApiError::GatewayError {
                    code: message["systemMessageType"]
                        .as_str()
                        .unwrap_or("ChatworkAI")
                        .into(),
                    message: "Chatwork AI could not answer the question.".into(),
                });
            }
            Some("AiSecretaryAiMessage") => {
                let raw = message["message"]
                    .as_str()
                    .ok_or_else(|| ApiError::Parse("Missing Chatwork AI answer.".into()))?;
                let envelope: Value = serde_json::from_str(raw)
                    .map_err(|error| ApiError::Parse(error.to_string()))?;
                let node = &envelope["node"];
                if node["type"] != "ai_search_result" {
                    return Err(ApiError::Parse(
                        "Unexpected Chatwork AI answer format.".into(),
                    ));
                }
                let answer = Answer::deserialize(node)
                    .map_err(|error| ApiError::Parse(error.to_string()))?;
                return Ok(Some(answer));
            }
            _ => {}
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ai_answer_with_sources_and_ignores_pending_user_message() {
        let user = json!({"node": {"__typename": "AiSecretaryUserMessage"}});
        assert!(
            parse_result(&json!({"node": {"messages": {"edges": [user]}}}))
                .unwrap()
                .is_none()
        );
        let result = json!({"node": {
            "type": "ai_search_result", "query": "Bàn giao", "answer": "Thứ Hai",
            "content": [{"type":"paragraph","text":"Thứ Hai"}],
            "sources": [{"room_id":"21","messages":[{"message_id":"99","account_id":"42","excerpt":"Bàn giao thứ Hai."}]}]
        }});
        let data = json!({"node": {"messages": {"edges": [{
            "node": {"__typename": "AiSecretaryAiMessage", "message": result.to_string()}
        }]}}});
        let answer = parse_result(&data).unwrap().unwrap();
        assert_eq!(answer.answer.as_deref(), Some("Thứ Hai"));
        assert_eq!(answer.sources[0].messages[0].message_id, "99");
        assert!(matches!(
            answer.content.unwrap()[0],
            AnswerBlock::Paragraph { .. }
        ));
        let empty: Answer = serde_json::from_value(json!({
            "query": "Bàn giao", "answer": null, "content": null, "sources": [],
        }))
        .unwrap();
        assert!(empty.content.is_none());
    }

    #[test]
    fn handles_chatwork_system_messages_and_respects_title_utf16_limit() {
        let data = json!({"node": {"messages": {"edges": [{
            "node": {"__typename": "AiSecretarySystemMessage", "systemMessageType": "AI_INPUT_BLOCKED"}
        }]}}});
        assert!(
            matches!(parse_result(&data), Err(ApiError::GatewayError { code, .. }) if code == "AI_INPUT_BLOCKED")
        );
        let question = format!("{}😀", "a".repeat(255));
        assert_eq!(search_title(&question).len(), 255);
    }
}
