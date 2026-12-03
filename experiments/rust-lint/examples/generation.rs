#[cfg(feature = "writer")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufRead, Write};

    let mut output = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let input = serde_json::from_str(&line?)?;
        let result = citesync_rust::generation::generate_preview(&input);
        writeln!(output, "{}", serde_json::to_string(&result)?)?;
    }
    Ok(())
}

#[cfg(not(feature = "writer"))]
fn main() {}
