use crate::models::MockOptions;
use anyhow::{Context, Result};
use chrono::{Datelike, Local, Months, NaiveDate, TimeDelta};
use fake::Fake;
use rand::RngExt;

/// Generate a random first name
pub fn generate_first_name(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, name::FirstName))
}

/// Generate a random last name
pub fn generate_last_name(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, name::LastName))
}

/// Generate a full name (first + last)
pub fn generate_full_name(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, name::Name))
}

/// Generate a random email address
pub fn generate_email(options: &MockOptions) -> Result<String> {
    let first_name = localized!(options.locale, name::FirstName).to_lowercase();
    let last_name = localized!(options.locale, name::LastName).to_lowercase();
    let domains = [
        "gmail.com",
        "yahoo.com",
        "hotmail.com",
        "outlook.com",
        "example.com",
    ];
    let domain = domains[rand::rng().random_range(0..domains.len())];

    Ok(format!("{first_name}.{last_name}@{domain}"))
}

/// Generate a phone number
pub fn generate_phone(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, phone_number::PhoneNumber))
}

/// Generate a street name
pub fn generate_street(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, address::StreetName))
}

/// Generate a city name
pub fn generate_city(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, address::CityName))
}

/// Generate a state name
pub fn generate_state(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, address::StateName))
}

/// Generate a country name
pub fn generate_country(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, address::CountryName))
}

/// Generate a postal/zip code
pub fn generate_postal_code(options: &MockOptions) -> Result<String> {
    Ok(localized!(options.locale, address::PostCode))
}

/// Generate a full address
pub fn generate_address(options: &MockOptions) -> Result<String> {
    let street_number: u32 = (1..9999).fake();
    let street_name = localized!(options.locale, address::StreetName);
    let city = localized!(options.locale, address::CityName);
    let state = localized!(options.locale, address::StateAbbr);
    let zip = localized!(options.locale, address::PostCode);

    Ok(format!(
        "{street_number} {street_name}, {city}, {state} {zip}"
    ))
}

/// Generate the birthday of a person who is `options.age` years old today
/// (by default a random age from 18 to 79).
pub fn generate_birthday(options: &MockOptions) -> Result<String> {
    let today = Local::now().date_naive();
    let age = options
        .age
        .unwrap_or_else(|| rand::rng().random_range(18..80));

    let (first, last) = birthday_window(today, age).with_context(|| {
        format!(
            "birth year {} is outside the representable date range",
            i64::from(today.year()) - i64::from(age)
        )
    })?;
    let days_before_last = rand::rng().random_range(0..=(last - first).num_days());
    let birthday = last - TimeDelta::days(days_before_last);

    Ok(birthday.format("%Y-%m-%d").to_string())
}

/// The first and the last birthday of the people who are `age` years old on
/// `today`, or `None` when one of them is not a representable date. In a year
/// without a February 29, the 28th stands for it.
fn birthday_window(today: NaiveDate, age: u32) -> Option<(NaiveDate, NaiveDate)> {
    let years_ago = |years: u32| today.checked_sub_months(Months::new(years.checked_mul(12)?));
    let first = years_ago(age.checked_add(1)?)?.succ_opt()?;

    Some((first, years_ago(age)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DataType, Locale};
    use rstest::rstest;

    fn options() -> MockOptions {
        MockOptions {
            data_type: DataType::Email,
            min: None,
            max: None,
            length: None,
            precision: None,
            age: None,
            past: false,
            future: false,
            range: None,
            locale: Locale::En,
        }
    }

    #[test]
    fn generate_email_is_lowercase_with_known_domain() {
        let email = generate_email(&options()).unwrap();
        assert!(email.contains('@'));
        assert_eq!(email, email.to_lowercase());
        let domain = email.split('@').nth(1).unwrap();
        let known = [
            "gmail.com",
            "yahoo.com",
            "hotmail.com",
            "outlook.com",
            "example.com",
        ];
        assert!(known.contains(&domain));
    }

    #[rstest]
    #[case::adult(30)]
    #[case::newborn(0)]
    fn generate_birthday_matches_requested_age(#[case] age: u32) {
        let mut opts = options();
        opts.age = Some(age);

        for _ in 0..1000 {
            let before = Local::now().date_naive();
            let birthday = generate_birthday(&opts).unwrap();
            let after = Local::now().date_naive();

            let parsed = NaiveDate::parse_from_str(&birthday, "%Y-%m-%d").unwrap();
            assert!(
                [before, after]
                    .iter()
                    .any(|today| today.years_since(parsed) == Some(age)),
                "{birthday} is not {age} years before {after}"
            );
        }
    }

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[rstest]
    #[case::an_ordinary_day("2026-12-26", 30, "1995-12-27", "1996-12-26")]
    #[case::age_zero("2026-12-26", 0, "2025-12-27", "2026-12-26")]
    #[case::new_year("2026-01-01", 5, "2020-01-02", "2021-01-01")]
    #[case::a_leap_day("2024-02-29", 1, "2022-03-01", "2023-02-28")]
    #[case::a_leap_day_to_a_leap_day("2024-02-29", 4, "2019-03-01", "2020-02-29")]
    #[case::the_day_before_a_leap_birthday("2025-02-28", 0, "2024-02-29", "2025-02-28")]
    fn the_birthday_window_holds_exactly_the_people_of_that_age(
        #[case] today: &str,
        #[case] age: u32,
        #[case] first: &str,
        #[case] last: &str,
    ) {
        let today = date(today);

        let window = birthday_window(today, age).unwrap();

        assert_eq!(window, (date(first), date(last)));
        let age_of = |birthday: NaiveDate| today.years_since(birthday);
        assert_eq!(age_of(window.0), Some(age));
        assert_eq!(age_of(window.1), Some(age));
        assert_eq!(age_of(window.0.pred_opt().unwrap()), Some(age + 1));
        assert_ne!(age_of(window.1.succ_opt().unwrap()), Some(age));
    }

    #[rstest]
    #[case::before_the_first_date(300_000)]
    #[case::more_months_than_fit(u32::MAX)]
    fn a_birth_year_without_a_date_is_an_error(#[case] age: u32) {
        let mut opts = options();
        opts.age = Some(age);

        let error = generate_birthday(&opts).unwrap_err().to_string();

        assert!(error.starts_with("birth year -"), "{error}");
        assert!(error.ends_with("is outside the representable date range"));
    }

    #[test]
    fn generate_address_has_comma_separated_parts() {
        let address = generate_address(&options()).unwrap();
        assert!(address.matches(',').count() >= 2);
    }

    #[rstest]
    #[case::first_name(generate_first_name)]
    #[case::last_name(generate_last_name)]
    #[case::full_name(generate_full_name)]
    #[case::phone(generate_phone)]
    #[case::street(generate_street)]
    #[case::city(generate_city)]
    #[case::state(generate_state)]
    #[case::country(generate_country)]
    #[case::postal_code(generate_postal_code)]
    fn generator_output_is_non_empty(#[case] generator: fn(&MockOptions) -> Result<String>) {
        assert!(!generator(&options()).unwrap().is_empty());
    }
}
