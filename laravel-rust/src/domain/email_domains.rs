//! Classifies email addresses by domain: free webmail or an organisation's own domain. Used for
//! explanatory integrity signals only; nothing is ever rejected or ranked on this basis.

/// Free webmail and consumer ISP mailboxes, including the Australian ones.
const WEBMAIL_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "outlook.com.au",
    "hotmail.com",
    "hotmail.com.au",
    "live.com",
    "live.com.au",
    "msn.com",
    "yahoo.com",
    "yahoo.com.au",
    "ymail.com",
    "rocketmail.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "bigpond.com",
    "bigpond.com.au",
    "bigpond.net.au",
    "telstra.com",
    "optusnet.com.au",
    "iinet.net.au",
    "westnet.com.au",
    "tpg.com.au",
    "internode.on.net",
    "dodo.com.au",
    "aapt.net.au",
    "ozemail.com.au",
    "aol.com",
    "protonmail.com",
    "proton.me",
    "pm.me",
    "gmx.com",
    "gmx.net",
    "mail.com",
    "zoho.com",
    "yandex.com",
    "fastmail.com",
    "fastmail.fm",
    "tutanota.com",
    "hey.com",
    "qq.com",
    "163.com",
];

/// Webmail brands that register many country domains, such as `yahoo.co.uk` or `hotmail.fr`.
const WEBMAIL_BRANDS: &[&str] = &["gmail", "hotmail", "outlook", "live", "yahoo", "icloud", "bigpond"];

/// Organisation names that say there's no employer behind the address.
const PERSONAL_ORGANISATIONS: &[&str] = &[
    "",
    "-",
    "n/a",
    "na",
    "none",
    "personal",
    "self",
    "self-employed",
    "self employed",
    "freelance",
    "freelancer",
    "sole trader",
    "contractor",
    "independent",
    "private",
    "family friend",
    "friend",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainKind {
    Webmail,
    Organisational,
    Invalid,
}

pub fn domain_of(email: &str) -> Option<String> {
    let (local, domain) = email.trim().rsplit_once('@')?;
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    (!local.is_empty() && domain.contains('.') && !domain.starts_with('.')).then_some(domain)
}

pub fn classify(email: &str) -> DomainKind {
    let Some(domain) = domain_of(email) else {
        return DomainKind::Invalid;
    };
    let brand = domain.split('.').next().unwrap_or_default();
    if WEBMAIL_DOMAINS.contains(&domain.as_str()) || WEBMAIL_BRANDS.contains(&brand) {
        DomainKind::Webmail
    } else {
        DomainKind::Organisational
    }
}

pub fn is_webmail(email: &str) -> bool {
    classify(email) == DomainKind::Webmail
}

/// Whether a stated organisation reads like an employer rather than a personal connection.
pub fn looks_corporate(organisation: &str) -> bool {
    let name = organisation.trim().to_lowercase();
    !PERSONAL_ORGANISATIONS.contains(&name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_webmail_and_organisational_domains() {
        assert_eq!(classify("jane@gmail.com"), DomainKind::Webmail);
        assert_eq!(classify("Jane@BigPond.com"), DomainKind::Webmail);
        assert_eq!(classify("jane@yahoo.co.uk"), DomainKind::Webmail);
        assert_eq!(classify("jane@hotmail.fr"), DomainKind::Webmail);
        assert_eq!(classify("jane@defence.gov.au"), DomainKind::Organisational);
        assert_eq!(classify("jane@acme.com.au"), DomainKind::Organisational);
        assert_eq!(classify("not-an-email"), DomainKind::Invalid);
        assert_eq!(classify("@gmail.com"), DomainKind::Invalid);
    }

    #[test]
    fn tells_employers_from_personal_connections() {
        assert!(looks_corporate("Department of Defence"));
        assert!(!looks_corporate(" Self-employed "));
        assert!(!looks_corporate("N/A"));
    }
}
