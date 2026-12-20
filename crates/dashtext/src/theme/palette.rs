//! Resolve the bundled Dashtext template from Omarchy's active colors.toml.
//! Only the bundled template supplies expressions. User values remain data.
use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use serde_json::Value;
use toml::Table;

const TEMPLATE: &str = include_str!("../../../../resources/omarchy/dashtext.json.tpl");

pub(super) fn render(source: &str) -> Result<Value> {
    let fields = source.parse::<Table>()?;
    let mut palette: Value = serde_json::from_str(TEMPLATE)?;
    palette["mode"] = Value::from(field(&fields, "mode")?);
    for entry in palette["colors"]
        .as_object_mut()
        .context("missing colors")?
        .values_mut()
    {
        let token = entry
            .as_str()
            .and_then(|s| s.strip_prefix("{{ "))
            .and_then(|s| s.strip_suffix(" }}"))
            .context("invalid palette token")?;
        let color = match token.split_whitespace().collect::<Vec<_>>().as_slice() {
            [name] => field(&fields, name)?.to_owned(),
            ["mix", start, end, amount] => {
                let percent = amount
                    .strip_suffix('%')
                    .context("missing percentage")?
                    .parse::<u32>()?;
                mix(field(&fields, start)?, field(&fields, end)?, percent)?
            }
            _ => anyhow::bail!("unsupported palette token"),
        };
        *entry = Value::String(color);
    }
    Ok(palette)
}

fn field<'a>(fields: &'a Table, name: &str) -> Result<&'a str> {
    fields
        .get(name)
        .and_then(toml::Value::as_str)
        .with_context(|| format!("missing {name}"))
}

// Match Omarchy's per-channel rounding for the integer percentages in our template.
fn mix(start: &str, end: &str, percent: u32) -> Result<String> {
    ensure!(percent <= 100, "invalid percentage");
    let rgb = |s: &str| -> Result<u32> {
        let hex = s.strip_prefix('#').context("expected RGB color")?;
        ensure!(
            hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid RGB color"
        );
        Ok(u32::from_str_radix(hex, 16)?)
    };
    let (a, b) = (rgb(start)?, rgb(end)?);
    let mut mixed = 0;
    for shift in [16, 8, 0] {
        let left = (a >> shift) & 255;
        let right = (b >> shift) & 255;
        mixed = (mixed << 8) | ((left * (100 - percent) + right * percent + 50) / 100);
    }
    Ok(format!("#{mixed:06x}"))
}
