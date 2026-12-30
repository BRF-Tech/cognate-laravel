//! What Symfony answers in another way since a patch release of each of its branches: the generated
//! app answers as the releases the PHP app runs do (`vendor/`'s, else the ones `composer.lock`
//! pins).

use crate::facts::Facts;
use crate::models::in_range;

/// Each rule as the app's Symfony has it. The default is the older answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SymfonyRules {
    /// The error page has a `viewport` line (symfony/error-handler,
    /// `Resources/views/error.html.php`).
    pub error_page_viewport: bool,
    /// An attachment for Internet Explorer before 9 over HTTPS has `Cache-Control: private`, not
    /// none (symfony/http-foundation, `Response::ensureIEOverSSLCompatibility`).
    pub attachment_stays_private: bool,
    /// A locale's region can be three digits, as in `es-419` (symfony/http-foundation,
    /// `Request::getLanguageComponents`).
    pub numeric_regions: bool,
    /// A query with names PHP reads as one (`a.b` and `a_b`) keeps its pairs in their order
    /// (symfony/http-foundation, `Request::normalizeQueryString`).
    pub same_names_in_order: bool,
}

/// The first release of each branch with all of them; the 8.0 branch has none.
const SINCE: [&str; 3] = [">=7.4.28 <8", ">=8.1.16 <8.2", ">=8.2.3"];

/// The rules of the app's Symfony; the older answers for a package without a version.
pub fn read(facts: &Facts) -> SymfonyRules {
    let version = |package| crate::error_pages::package_version(facts, package);
    rules(
        version("symfony/error-handler").as_deref(),
        version("symfony/http-foundation").as_deref(),
    )
}

fn rules(error_handler: Option<&str>, http_foundation: Option<&str>) -> SymfonyRules {
    let since = |version: Option<&str>| {
        version.is_some_and(|v| SINCE.iter().any(|range| in_range(range, v) == Some(true)))
    };
    let foundation = since(http_foundation);
    SymfonyRules {
        error_page_viewport: since(error_handler),
        attachment_stays_private: foundation,
        numeric_regions: foundation,
        same_names_in_order: foundation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_answers_as_its_own_symfony() {
        for (version, new) in [
            (Some("v7.2.0"), false),
            (Some("v7.4.27"), false),
            (Some("v7.4.28"), true),
            (Some("7.4.30"), true),
            (Some("v8.0.15"), false),
            (Some("v8.1.15"), false),
            (Some("v8.1.16"), true),
            (Some("v8.2.2"), false),
            (Some("v8.2.3"), true),
            (Some("7.4.x-dev"), false),
            (None, false),
        ] {
            let page = rules(version, None);
            assert_eq!(page.error_page_viewport, new, "{version:?}");
            assert!(!page.attachment_stays_private, "{version:?}");
            let foundation = SymfonyRules {
                error_page_viewport: false,
                attachment_stays_private: new,
                numeric_regions: new,
                same_names_in_order: new,
            };
            assert_eq!(rules(None, version), foundation, "{version:?}");
        }
    }
}
