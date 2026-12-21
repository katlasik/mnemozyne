//! The `TextCache` on AWS: a DynamoDB table (ADR 0008) keyed by the string attribute `key`, with the text in `text`.
//! Credentials and region come from the environment (the ECS task role).

use anyhow::Context;
use aws_sdk_dynamodb::{types::AttributeValue, Client};

use crate::services::{BoxFuture, TextCache};

const KEY: &str = "key";
const TEXT: &str = "text";

pub struct Dynamo {
    client: Client,
    table: String,
}

impl Dynamo {
    pub async fn from_env(table: String) -> Self {
        Self { client: Client::new(&aws_config::load_from_env().await), table }
    }
}

impl TextCache for Dynamo {
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, anyhow::Result<Option<String>>> {
        Box::pin(async move {
            let out = self
                .client
                .get_item()
                .table_name(&self.table)
                .key(KEY, AttributeValue::S(key.to_string()))
                .projection_expression("#t")
                .expression_attribute_names("#t", TEXT)
                .send()
                .await
                .context("DynamoDB get failed")?;
            Ok(out.item.and_then(|mut item| item.remove(TEXT)).and_then(|text| text.as_s().ok().cloned()))
        })
    }

    fn put<'a>(&'a self, key: &'a str, text: String) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.client
                .put_item()
                .table_name(&self.table)
                .item(KEY, AttributeValue::S(key.to_string()))
                .item(TEXT, AttributeValue::S(text))
                .send()
                .await
                .context("DynamoDB put failed")?;
            Ok(())
        })
    }
}
