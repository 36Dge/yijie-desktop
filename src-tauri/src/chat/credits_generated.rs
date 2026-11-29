// Generated from turn-credits.yaml. DO NOT EDIT.
#[derive(Clone,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreditView {
    pub state: CreditState,
    pub points_hundredths: Option<i64>,
    pub balance_hundredths: i64,
    pub revision: i64,
}
#[derive(Clone,Copy,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(rename_all="snake_case")]
pub enum CreditState { Unmetered, Pending, Settled }
