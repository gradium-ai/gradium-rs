//! `/usages`: the credits and what they were spent on.

use super::Seconds;
use crate::Client;
use anyhow::Result;

text! {
    /// An ISO 8601 date.
    IsoDate;
    BillingPeriod;
    PlanName;
}

number! {
    #[derive(Eq)]
    Credits(i64);
    #[derive(Eq)]
    Characters(i64);
}

/// Credit balance of the current billing period.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct CreditsSummary {
    #[builder(into)]
    pub remaining_credits: Credits,
    /// Credits the plan gives for the billing period.
    #[builder(into)]
    pub allocated_credits: Credits,
    #[builder(into)]
    pub billing_period: BillingPeriod,
    /// ISO 8601 date of the next rollover.
    #[serde(default)]
    #[builder(into)]
    pub next_rollover_date: Option<IsoDate>,
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(default, into)]
    pub plan_name: PlanName,
}

#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct UsageSummary {
    #[builder(into)]
    pub consumed_credits: Credits,
    #[builder(into)]
    pub egress_audio_duration: Seconds,
    pub egress_messages: u64,
    #[builder(into)]
    pub egress_text_size: Characters,
    #[builder(into)]
    pub ingress_audio_duration: Seconds,
    pub ingress_messages: u64,
    #[builder(into)]
    pub ingress_text_size: Characters,
    pub sessions: u64,
}

/// Credits and usage.
impl Client {
    /// The credit balance of the current billing period.
    pub async fn credits(&self) -> Result<CreditsSummary> {
        self.get("usages/credits", &()).await
    }

    /// What your organization has consumed.
    pub async fn usage_summary(&self) -> Result<UsageSummary> {
        self.get("usages/summary", &()).await
    }
}
