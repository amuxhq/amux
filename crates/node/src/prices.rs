//! What tokens cost at API prices, for the models whose provider does not
//! say itself: Claude costs its own work, Codex and Antigravity count only
//! tokens. It is what the same work would cost bought by the token, not
//! what a subscription pays.
//!
//! Each provider's standard price per million tokens, read from its price
//! page on 2026-12-10: developers.openai.com/api/docs/pricing,
//! ai.google.dev/gemini-api/docs/pricing and
//! platform.claude.com/docs/en/about-claude/pricing. Some models charge
//! more for a request whose prompt is very long (OpenAI past 272K tokens,
//! Claude Haiku 5.5 past 100K). Activity is kept in sums, not requests, so
//! the ordinary price stands for all of it and the cost reads low where
//! many prompts were that long.
//!
//! A model not listed has no price, and is never given a neighbour's: the
//! clients say it is not priced.

/// Thousandths of a US dollar per million tokens.
struct Price {
    model: &'static str,
    input: u64,
    cache_read: u64,
    cache_write: u64,
    output: u64,
}

const fn price(
    model: &'static str,
    input: u64,
    cache_read: u64,
    cache_write: u64,
    output: u64,
) -> Price {
    Price {
        model,
        input,
        cache_read,
        cache_write,
        output,
    }
}

const PRICES: &[Price] = &[
    price("gpt-6.2-astra", 8_000, 400, 10_000, 40_000),
    price("gpt-6.2-sol", 2_000, 100, 2_500, 10_000),
    price("gpt-6.1-sol", 2_000, 100, 2_500, 10_000),
    price("gpt-6.1-terra", 1_000, 50, 1_250, 5_000),
    price("gpt-6-astra", 10_000, 1_000, 12_500, 50_000),
    price("gpt-6-sol", 2_000, 200, 2_500, 10_000),
    price("gpt-6-luna", 100, 10, 125, 500),
    price("gpt-5.6-sol", 5_000, 500, 6_250, 30_000),
    price("gpt-5.6-terra", 2_000, 200, 2_500, 12_000),
    price("gpt-5.6-luna", 200, 20, 250, 1_200),
    // Gemini caches by itself and charges a write as any input.
    price("gemini-4-carbon", 4_000, 200, 4_000, 20_000),
    price("gemini-4-argon", 4_000, 200, 4_000, 20_000),
    price("gemini-4-neon", 3_000, 150, 3_000, 15_000),
    price("gemini-4-hydrogen", 1_500, 75, 1_500, 7_500),
    // Half this until the end of 2026, an introductory price.
    price("gemini-3.8-flash", 1_500, 150, 1_500, 7_500),
    price("claude-fable-5-2", 8_000, 200, 10_000, 40_000),
    price("claude-opus-5-5", 4_000, 200, 5_000, 20_000),
    price("claude-opus-5", 5_000, 500, 6_250, 25_000),
    price("claude-sonnet-5-5", 2_000, 100, 2_500, 10_000),
    price("claude-sonnet-5", 2_000, 200, 2_500, 10_000),
    price("claude-haiku-5-5", 100, 10, 125, 500),
];

/// What Antigravity ends a model's id in: how hard the model thinks, which
/// changes how many tokens it writes and not what one costs.
const EFFORTS: &[&str] = &["-low", "-medium", "-high", "-xhigh"];

/// What `used` costs, in millionths of a US dollar: the provider's own word
/// where it gave one, else by the list; None where the list does not name
/// the model.
pub(crate) fn cost(used: &store::usage::Used) -> Option<u64> {
    if used.cost_micros.is_some() {
        return used.cost_micros;
    }
    let model = EFFORTS
        .iter()
        .find_map(|effort| used.model.strip_suffix(effort))
        .unwrap_or(&used.model);
    let price = PRICES.iter().find(|price| price.model == model)?;
    let thousandths = used.input_tokens * price.input
        + used.cache_read_tokens * price.cache_read
        + used.cache_write_tokens * price.cache_write
        + used.output_tokens * price.output;
    Some(thousandths / 1_000)
}

#[cfg(test)]
mod tests {
    use store::usage::Used;

    use super::*;

    fn used(model: &str) -> Used {
        Used {
            model: model.into(),
            input_tokens: 1_000_000,
            cache_read_tokens: 2_000_000,
            cache_write_tokens: 0,
            output_tokens: 100_000,
            // Counted inside the output already.
            reasoning_tokens: 50_000,
            ..Used::default()
        }
    }

    #[test]
    fn each_kind_of_token_costs_its_own_price() {
        // $2 of input, $0.20 of cache, $1 of output.
        assert_eq!(cost(&used("gpt-6.2-sol")), Some(3_200_000));
    }

    #[test]
    fn a_models_effort_does_not_change_its_price() {
        assert_eq!(cost(&used("gemini-4-neon-xhigh")), Some(4_800_000));
        assert_eq!(
            cost(&used("gemini-4-neon")),
            cost(&used("gemini-4-neon-low"))
        );
    }

    #[test]
    fn the_providers_own_word_stands_over_the_list() {
        let said = Used {
            cost_micros: Some(7),
            ..used("gpt-6.2-sol")
        };
        assert_eq!(cost(&said), Some(7));
    }

    /// A cloud platform's name for a model, or one newer than this build,
    /// has no price rather than a guessed one.
    #[test]
    fn a_model_not_listed_has_no_price() {
        for model in [
            "gpt-7-sol",
            "us.anthropic.claude-opus-5-5-v1:0",
            "gpt-6-astra-law",
        ] {
            assert_eq!(cost(&used(model)), None, "{model}");
        }
    }
}
