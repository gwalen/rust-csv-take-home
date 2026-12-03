use std::fmt;
use std::str::FromStr;

use rust_decimal::Decimal;

use crate::domain::errors::TxAmountError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TxId(pub u32);

/// Exact signed money value, changed only through exact, overflow-checked arithmetic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Amount(Decimal);

impl Amount {
    /// Most decimal places an amount may have, in input and in output.
    pub const MAX_DECIMAL_PLACES: u32 = 4;

    /// Sum, or `None` on overflow. Like `Decimal`, it rounds digits that don't fit in 96 bits.
    pub fn checked_add(self, other: Amount) -> Option<Amount> {
        self.0.checked_add(other.0).map(Amount)
    }

    /// Difference, or `None` on overflow. Like `Decimal`, it rounds digits that don't fit in 96 bits.
    pub fn checked_sub(self, other: Amount) -> Option<Amount> {
        self.0.checked_sub(other.0).map(Amount)
    }

    pub fn is_positive(self) -> bool {
        self.0 > Decimal::ZERO
    }

    /// Decimal places of the value without trailing zeros: `1.50000` has 1.
    pub fn decimal_places(self) -> u32 {
        self.0.normalize().scale()
    }
}

impl FromStr for Amount {
    type Err = rust_decimal::Error;

    /// Parses the exact value, or fails rather than round. Trailing fractional zeros are dropped.
    fn from_str(amount_text: &str) -> Result<Self, Self::Err> {
        let significant_text = if amount_text.contains('.') {
            amount_text.trim_end_matches('0')
        } else {
            amount_text
        };

        Decimal::from_str_exact(significant_text).map(Amount)
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rounded_amount = self.0.round_dp(Self::MAX_DECIMAL_PLACES).normalize();
        write!(formatter, "{rounded_amount}")
    }
}

/// Amount of a deposit or withdrawal: positive, with at most 4 decimal places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxAmount(Amount);

impl TxAmount {
    pub fn new(amount: Amount) -> Result<Self, TxAmountError> {
        if !amount.is_positive() {
            return Err(TxAmountError::NonPositive);
        }
        if amount.decimal_places() > Amount::MAX_DECIMAL_PLACES {
            return Err(TxAmountError::TooPrecise);
        }
        Ok(Self(amount))
    }
}

impl FromStr for TxAmount {
    type Err = TxAmountError;

    fn from_str(amount_text: &str) -> Result<Self, Self::Err> {
        let amount = amount_text
            .parse::<Amount>()
            .map_err(TxAmountError::Unparsable)?;

        Self::new(amount)
    }
}

impl From<TxAmount> for Amount {
    fn from(tx_amount: TxAmount) -> Self {
        tx_amount.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_AMOUNT_TEXT: &str = "79228162514264337593543950335";

    fn parse_amount(amount_text: &str) -> Amount {
        amount_text.parse().unwrap()
    }

    fn format_amount(amount_text: &str) -> String {
        parse_amount(amount_text).to_string()
    }

    #[test]
    fn display_drops_trailing_zeros_and_keeps_the_sign() {
        assert_eq!(format_amount("1.5"), "1.5");
        assert_eq!(format_amount("1.0000"), "1");
        assert_eq!(format_amount("-2.25"), "-2.25");
        assert_eq!(Amount::default().to_string(), "0");
    }

    #[test]
    fn display_prints_negative_zero_as_zero() {
        assert_eq!(format_amount("-0.0000"), "0");
    }

    #[test]
    fn display_rounds_to_four_decimal_places() {
        assert_eq!(format_amount("1.23456"), "1.2346");
    }

    #[test]
    fn checked_add_returns_none_on_overflow() {
        let max_amount = parse_amount(MAX_AMOUNT_TEXT);

        assert_eq!(max_amount.checked_add(parse_amount("1")), None);
    }

    #[test]
    fn tx_amount_rejects_zero_negative_and_too_precise_amounts() {
        assert_eq!("0".parse::<TxAmount>(), Err(TxAmountError::NonPositive));
        assert_eq!("-1".parse::<TxAmount>(), Err(TxAmountError::NonPositive));
        assert_eq!(
            "1.23456".parse::<TxAmount>(),
            Err(TxAmountError::TooPrecise)
        );
        assert_eq!(
            "1.00001".parse::<TxAmount>(),
            Err(TxAmountError::TooPrecise)
        );
        assert!("1.2345".parse::<TxAmount>().is_ok());
    }

    #[test]
    fn tx_amount_accepts_trailing_zeros_past_four_places() {
        let tx_amount = "1.000000000000000000000000000000".parse::<TxAmount>();

        assert_eq!(tx_amount.map(Amount::from), Ok(parse_amount("1")));
    }

    #[test]
    fn tx_amount_text_that_would_round_is_rejected() {
        let tx_amount = format!("{MAX_AMOUNT_TEXT}.00001").parse::<TxAmount>();

        assert!(matches!(tx_amount, Err(TxAmountError::Unparsable(_))));
    }
}
