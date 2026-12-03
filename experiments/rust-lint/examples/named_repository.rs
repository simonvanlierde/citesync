use citesync_rust::named_repo::try_repository_plan;
use serde::Deserialize;
use serde_json::Value;
use std::io::{self, BufRead};

#[derive(Deserialize)]
struct Case {
    operation: String,
    payload: Value,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for input in io::stdin().lock().lines() {
        let Case { operation, payload } = serde_json::from_str(&input?)?;
        let output = try_repository_plan(&operation, &payload);
        println!("{}", serde_json::to_string(&output)?);
    }
    Ok(())
}
