use super::{NativeAuthError, NativeAuthRuntime, Workspace, GENERATION};
use crate::chat::credit_usage_labels::SendLabel;
use chrono::{DateTime, Utc};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsageQuery {
    from: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    page: i32,
    page_size: u8,
    revision: Option<i64>,
}

impl UsageQuery {
    pub(crate) fn starts_snapshot(&self) -> bool {
        self.revision.is_none()
    }

    fn path(&self) -> Result<String, NativeAuthError> {
        if self.page < 1
            || !matches!(self.page_size, 10 | 50 | 100)
            || self.from.is_some() != self.until.is_some()
            || self
                .from
                .zip(self.until)
                .is_some_and(|(from, until)| from >= until)
            || self
                .revision
                .is_some_and(|r| !(1..=9_007_199_254_740_991).contains(&r))
        {
            return Err(NativeAuthError::InvalidConfiguration);
        }
        let mut params = url::form_urlencoded::Serializer::new(String::new());
        params
            .append_pair("page", &self.page.to_string())
            .append_pair("page_size", &self.page_size.to_string());
        if let Some((from, until)) = self.from.zip(self.until) {
            params
                .append_pair("from", &from.to_rfc3339())
                .append_pair("until", &until.to_rfc3339());
        }
        if let Some(revision) = self.revision {
            params.append_pair("revision", &revision.to_string());
        }
        Ok(format!("/v1/me/credits/usage?{}", params.finish()))
    }
}

impl NativeAuthRuntime {
    pub(crate) async fn credit_overview(&self) -> Result<Value, NativeAuthError> {
        let epoch = *GENERATION.borrow();
        let ws = self.personal_current().await?;
        let service = self.personal_service()?;
        let token = service.access_token(None).await?;
        let mut result = service
            .transport
            .personal_json(
                Method::GET,
                "/v1/me/credits/overview",
                Some(ws.tenant_id),
                &token,
                None,
            )
            .await?;
        if self.personal_current().await? != ws || *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::SignedOut);
        }
        result
            .as_object_mut()
            .ok_or(NativeAuthError::ResponseRejected)?
            .retain(|k, _| {
                matches!(
                    k.as_str(),
                    "balance_hundredths"
                        | "debit_count"
                        | "revision"
                        | "latest_dated_debit"
                        | "claim_allowance"
                )
            });
        result
            .get_mut("claim_allowance")
            .and_then(Value::as_object_mut)
            .ok_or(NativeAuthError::ResponseRejected)?
            .retain(|k, _| {
                matches!(
                    k.as_str(),
                    "threshold_hundredths"
                        | "amount_hundredths"
                        | "claimed_count"
                        | "lifetime_limit"
                )
            });
        if let Some(debit) = result.get_mut("latest_dated_debit") {
            debit
                .as_object_mut()
                .ok_or(NativeAuthError::ResponseRejected)?
                .retain(|k, _| matches!(k.as_str(), "points_hundredths" | "occurred_at"));
        }
        Ok(result)
    }

    pub(crate) async fn claim_credits(
        &self,
        ws: Workspace,
        operation: Uuid,
        revision: i64,
    ) -> Result<Value, NativeAuthError> {
        if operation.is_nil() || !(1..=9_007_199_254_740_991).contains(&revision) {
            return Err(NativeAuthError::InvalidConfiguration);
        }
        let epoch = *GENERATION.borrow();
        if self.personal_current().await? != ws {
            return Err(NativeAuthError::InvalidTenant);
        }
        let service = self.personal_service()?;
        let token = service.access_token(None).await?;
        if self.personal_current().await? != ws || *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::SignedOut);
        }
        let result = service
            .transport
            .personal_json(
                Method::POST,
                "/v1/me/credits/claims",
                Some(ws.tenant_id),
                &token,
                Some((
                    Some(operation),
                    serde_json::json!({"expected_revision": revision}),
                )),
            )
            .await;
        if self.personal_current().await? != ws || *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::SignedOut);
        }
        let mut receipt = result?;
        receipt
            .as_object_mut()
            .ok_or(NativeAuthError::ResponseRejected)?
            .retain(|k, _| {
                matches!(
                    k.as_str(),
                    "operation_id"
                        | "revision"
                        | "balance_hundredths"
                        | "amount_hundredths"
                        | "claim_number"
                )
            });
        Ok(receipt)
    }

    pub(crate) async fn credit_usage(&self, query: &UsageQuery) -> Result<Value, NativeAuthError> {
        let path = query.path()?;
        let epoch = *GENERATION.borrow();
        let ws = self.personal_current().await?;
        let service = self.personal_service()?;
        let token = service.access_token(None).await?;
        let mut value = service
            .transport
            .personal_json(Method::GET, &path, Some(ws.tenant_id), &token, None)
            .await?;
        if self.personal_current().await? != ws || *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::SignedOut);
        }
        let page = value
            .as_object_mut()
            .ok_or(NativeAuthError::ResponseRejected)?;
        page.retain(|k, _| matches!(k.as_str(), "items" | "total" | "revision"));
        let items = page
            .get_mut("items")
            .and_then(Value::as_array_mut)
            .filter(|rows| rows.len() <= usize::from(query.page_size))
            .ok_or(NativeAuthError::ResponseRejected)?;
        for item in items {
            item.as_object_mut()
                .ok_or(NativeAuthError::ResponseRejected)?
                .retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "posting_id" | "points_hundredths" | "occurred_at" | "task_title" | "model"
                    )
                });
        }
        Ok(value)
    }

    pub(crate) async fn fill_usage_labels(
        &self,
        ws: Workspace,
        labels: &[SendLabel],
    ) -> Result<(), NativeAuthError> {
        let epoch = *GENERATION.borrow();
        if self.personal_current().await? != ws {
            return Err(NativeAuthError::InvalidTenant);
        }
        let service = self.personal_service()?;
        let token = service.access_token(None).await?;
        let labels =
            serde_json::to_value(labels).map_err(|_| NativeAuthError::InvalidConfiguration)?;
        service
            .transport
            .personal_json(
                Method::PUT,
                "/v1/me/credits/usage-labels",
                Some(ws.tenant_id),
                &token,
                Some((None, labels)),
            )
            .await?;
        if self.personal_current().await? != ws || *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::SignedOut);
        }
        Ok(())
    }
}
