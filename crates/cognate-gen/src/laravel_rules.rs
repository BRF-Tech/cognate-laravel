//! What Laravel answers in another way since a release of its major: the generated app answers as
//! the release php-facts names (`generator.laravel`, what `composer.lock` installed) does.

use crate::models::in_range;

/// Each rule as the app's Laravel has it. The default is the older answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaravelRules {
    /// A model that isn't found is `Not Found` where `APP_DEBUG` is off, not the text that names
    /// its class and key (`Handler::prepareException`, laravel/framework#63108).
    pub missing_model_hidden: bool,
    /// A rule key that ends in `*` keeps the input's order (`ValidationData`,
    /// laravel/framework#63201, #63227).
    pub wildcards_in_order: bool,
    /// `date_equals` names other fields, so a `*` in its argument is the field's own index
    /// (`Validator::$dependentRules`, laravel/framework#63105).
    pub date_equals_depends: bool,
    /// A signed URL has one `expires`, of digits alone (`UrlGenerator::signatureHasNotExpired`,
    /// laravel/framework#63248, #63251).
    pub expires_once: bool,
}

/// The rules of a release, and a warning when the facts don't name one.
pub fn read(version: Option<&str>) -> (LaravelRules, Option<String>) {
    let since = |range| version.and_then(|v| in_range(range, v));
    let Some(since_13_50) = since(">=13.50 <14") else {
        let named = version.map_or("no Laravel version".to_owned(), |v| {
            format!("a Laravel version that can't be read, `{v}`")
        });
        return (
            LaravelRules::default(),
            Some(format!(
                "php-facts records {named} (`generator.laravel`): the app answers as Laravel did before 13.50, so a model that isn't found is a 404 that names its class and key. Collect the facts again with php/bin/cognate-facts, which records the version."
            )),
        );
    };
    // On Laravel's 12.x branch after 12.78.0, so in the release that follows it (not out yet).
    let both = since_13_50 || since(">=12.79 <13") == Some(true);
    (
        LaravelRules {
            missing_model_hidden: since_13_50,
            wildcards_in_order: both,
            date_equals_depends: since_13_50,
            expires_once: both,
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_answers_as_its_own_laravel() {
        for (version, own, both) in [
            ("13.49.0", false, false),
            ("v13.50.0", true, true),
            ("13.50.1", true, true),
            ("13.51.0", true, true),
            ("12.78.0", false, false),
            ("v12.79.0", false, true),
            ("14.0.0", false, false),
        ] {
            let rules = LaravelRules {
                missing_model_hidden: own,
                wildcards_in_order: both,
                date_equals_depends: own,
                expires_once: both,
            };
            assert_eq!(read(Some(version)), (rules, None), "{version}");
        }
        for version in [None, Some("dev-main")] {
            let (rules, warning) = read(version);
            assert_eq!(rules, LaravelRules::default(), "{version:?}");
            assert!(warning.unwrap().contains("before 13.50"), "{version:?}");
        }
    }
}
