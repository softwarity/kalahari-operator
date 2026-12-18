//! What a namespace may declare: the `KalahariTenancyPolicy` resources that
//! apply to it and to the broker, and whether an address, user or grant
//! falls within one of them.
//!
//! A resource in the broker's own namespace is always allowed (its
//! administrators deploy it), and so is one in a namespace the broker's
//! `tenancy.allowedNamespaces` names. Anywhere else, nothing is allowed
//! unless a policy says so.

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;

use crate::crd::{BrokerRef, KalahariTenancyPolicy, Permission};

/// Whether `pattern` (Kalahari's wildcards: `.`-separated words, `*` one
/// word, `#` zero or more) matches every address `requested` matches
/// (`requested` may be a plain address, or a pattern itself). Errs on the
/// side of "no".
pub fn covers(pattern: &str, requested: &str) -> bool {
    let a: Vec<&str> = pattern.split('.').collect();
    let p: Vec<&str> = requested.split('.').collect();
    covers_words(&a, &p)
}

fn covers_words(a: &[&str], p: &[&str]) -> bool {
    match (a.first(), p.first()) {
        (None, None) => true,
        (None, Some(_)) => false,
        (Some(&"#"), _) => covers_words(&a[1..], p) || (!p.is_empty() && covers_words(a, &p[1..])),
        (Some(_), None) => false,
        // `#` requested: zero or many words, which no single word covers.
        (Some(_), Some(&"#")) => false,
        (Some(&"*"), Some(_)) => covers_words(&a[1..], &p[1..]),
        (Some(w), Some(x)) => w == x && covers_words(&a[1..], &p[1..]),
    }
}

/// A glob where `*` matches any run of characters.
pub fn glob(pattern: &str, s: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == s;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if s.len() < first.len() + last.len() || !s.starts_with(first) || !s.ends_with(last) {
        return false;
    }
    let mut rest = &s[first.len()..s.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

/// Whether a label selector selects these labels.
pub fn selects(sel: &LabelSelector, labels: &BTreeMap<String, String>) -> bool {
    if let Some(m) = &sel.match_labels
        && m.iter().any(|(k, v)| labels.get(k) != Some(v))
    {
        return false;
    }
    for e in sel.match_expressions.iter().flatten() {
        let v = labels.get(&e.key);
        let values = e.values.clone().unwrap_or_default();
        let ok = match e.operator.as_str() {
            "In" => v.is_some_and(|v| values.contains(v)),
            "NotIn" => v.is_none_or(|v| !values.contains(v)),
            "Exists" => v.is_some(),
            "DoesNotExist" => v.is_none(),
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// The policies that apply to a resource declaring in a broker.
pub struct Scope<'a> {
    policies: Vec<&'a KalahariTenancyPolicy>,
    /// The broker's own namespace, or one of its `allowedNamespaces`:
    /// everything is allowed.
    open: bool,
}

impl<'a> Scope<'a> {
    /// `namespace` (with its labels): the resource's; `broker`, as the
    /// resource refers to it, in `broker_namespace`, allowing everything to
    /// `allowed` (its `tenancy.allowedNamespaces`).
    pub fn new(
        all: &'a [KalahariTenancyPolicy],
        namespace: &str,
        labels: &BTreeMap<String, String>,
        broker: &BrokerRef,
        broker_namespace: &str,
        allowed: &[String],
    ) -> Scope<'a> {
        let policies = all
            .iter()
            .filter(|p| {
                let s = &p.spec;
                let by_name = s.namespaces.iter().any(|n| glob(n, namespace));
                let by_label = s
                    .namespace_selector
                    .as_ref()
                    .is_some_and(|sel| selects(sel, labels));
                let broker_ok = s.brokers.is_empty()
                    || s.brokers.iter().any(|b| {
                        b.name == broker.name
                            && b.namespace.as_deref().unwrap_or(broker_namespace)
                                == broker_namespace
                    });
                (by_name || by_label) && broker_ok
            })
            .collect();
        Scope {
            policies,
            open: namespace == broker_namespace || allowed.iter().any(|g| glob(g, namespace)),
        }
    }

    /// Whether `address` (a name or a pattern) may be declared.
    pub fn address(&self, address: &str) -> Result<(), String> {
        if self.open
            || self
                .policies
                .iter()
                .any(|p| p.spec.addresses.iter().any(|a| covers(a, address)))
        {
            return Ok(());
        }
        Err(format!(
            "{address} is outside the addresses the tenancy policies allow this namespace"
        ))
    }

    /// Whether a user name may be taken.
    pub fn user(&self, username: &str) -> Result<(), String> {
        if self.open
            || self
                .policies
                .iter()
                .any(|p| p.spec.users.iter().any(|u| glob(u, username)))
        {
            return Ok(());
        }
        Err(format!(
            "user name {username} is outside the users the tenancy policies allow this namespace"
        ))
    }

    /// Whether a certificate subject may sign in.
    pub fn subject(&self, subject: &str) -> Result<(), String> {
        if self.open
            || self
                .policies
                .iter()
                .any(|p| p.spec.certificate_subjects.iter().any(|u| glob(u, subject)))
        {
            return Ok(());
        }
        Err(format!(
            "certificate subject {subject} is outside those the tenancy policies allow this namespace"
        ))
    }

    /// Whether `permission` may be granted on `pattern`.
    pub fn grant(&self, pattern: &str, permission: Permission) -> Result<(), String> {
        if self.open
            || self.policies.iter().any(|p| {
                p.spec.grants.iter().any(|g| {
                    g.permissions.contains(&permission)
                        && g.addresses.iter().any(|a| covers(a, pattern))
                })
            })
        {
            return Ok(());
        }
        Err(format!(
            "{permission:?} on {pattern} is outside what the tenancy policies let this namespace grant"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::{GrantRule, KalahariTenancyPolicySpec};

    #[test]
    fn patterns_cover_what_they_match_only() {
        assert!(covers("shop.#", "shop.orders"));
        assert!(covers("shop.#", "shop"));
        assert!(covers("shop.#", "shop.orders.eu"));
        assert!(covers("shop.#", "shop.*"));
        assert!(covers("shop.#", "shop.#"));
        assert!(covers("#", "anything.at.all"));
        assert!(covers("shop.*", "shop.orders"));
        assert!(covers("shop.*.eu", "shop.*.eu"));
        assert!(!covers("shop.*", "shop.orders.eu"));
        assert!(!covers("shop.*", "shop.#"), "# may be many words");
        assert!(!covers("shop.orders", "shop.*"));
        assert!(!covers("shop.#", "shopping.orders"));
        assert!(!covers("shop.#", "#"));
        assert!(!covers("shop.orders", "shop.orders.eu"));
        assert!(covers("shop.orders", "shop.orders"));
    }

    #[test]
    fn globs() {
        assert!(glob("shop-*", "shop-orders"));
        assert!(glob("*", "x"));
        assert!(glob("a*b*c", "aXXbYYc"));
        assert!(!glob("shop-*", "shopping"));
        assert!(glob("CN=*,O=Shop", "CN=svc,O=Shop"));
        assert!(!glob("exact", "exact2"));
        assert!(!glob("ab*ba", "aba"));
    }

    fn policy(namespaces: &[&str]) -> KalahariTenancyPolicy {
        KalahariTenancyPolicy::new(
            "p",
            KalahariTenancyPolicySpec {
                namespaces: namespaces.iter().map(|s| s.to_string()).collect(),
                namespace_selector: None,
                brokers: vec![],
                addresses: vec!["shop.#".into()],
                users: vec!["shop-*".into()],
                certificate_subjects: vec![],
                grants: vec![GrantRule {
                    addresses: vec!["shop.#".into(), "catalog.events".into()],
                    permissions: vec![Permission::Consume],
                }],
            },
        )
    }

    #[test]
    fn a_namespace_gets_what_its_policies_allow() {
        let all = vec![policy(&["shop", "shop-*"])];
        let broker = BrokerRef {
            name: "kalahari".into(),
            namespace: Some("messaging".into()),
        };
        let none = BTreeMap::new();
        let s = Scope::new(&all, "shop", &none, &broker, "messaging", &[]);
        assert!(s.address("shop.orders").is_ok());
        assert!(s.address("billing.invoices").is_err());
        assert!(s.user("shop-api").is_ok());
        assert!(s.user("admin").is_err());
        assert!(s.grant("catalog.events", Permission::Consume).is_ok());
        assert!(s.grant("catalog.events", Permission::Send).is_err());
        assert!(s.grant("catalog.#", Permission::Consume).is_err());
        let other = Scope::new(&all, "billing", &none, &broker, "messaging", &[]);
        assert!(other.address("shop.orders").is_err(), "no policy: refused");
        let own = Scope::new(&all, "messaging", &none, &broker, "messaging", &[]);
        assert!(own.address("anything").is_ok(), "the broker's namespace");
    }

    /// Whether a scope allows everything: an address, a user, a certificate
    /// subject and a grant no policy names.
    fn allows_everything(s: &Scope) -> bool {
        s.address("billing.invoices").is_ok()
            && s.address("#").is_ok()
            && s.user("admin").is_ok()
            && s.subject("CN=anyone").is_ok()
            && s.grant("#", Permission::Manage).is_ok()
    }

    /// Whether a scope refuses all of it.
    fn refuses_everything(s: &Scope) -> bool {
        s.address("billing.invoices").is_err()
            && s.address("#").is_err()
            && s.user("admin").is_err()
            && s.subject("CN=anyone").is_err()
            && s.grant("#", Permission::Manage).is_err()
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_brokers_own_namespace_is_allowed_everything() {
        let broker = BrokerRef {
            name: "kalahari".into(),
            namespace: None,
        };
        let none = BTreeMap::new();
        for allowed in [names(&[]), names(&["team-*"])] {
            let s = Scope::new(&[], "messaging", &none, &broker, "messaging", &allowed);
            assert!(allows_everything(&s), "allowed: {allowed:?}");
        }
    }

    #[test]
    fn an_allowed_namespace_needs_no_policy() {
        let broker = BrokerRef {
            name: "kalahari".into(),
            namespace: Some("messaging".into()),
        };
        let none = BTreeMap::new();
        let scope = |ns, allowed: &[&str]| {
            allows_everything(&Scope::new(
                &[],
                ns,
                &none,
                &broker,
                "messaging",
                &names(allowed),
            ))
        };
        // By name, by glob, every namespace.
        assert!(scope("billing", &["shop", "billing"]));
        assert!(scope("team-b", &["team-*"]));
        assert!(scope("anything", &["*"]));
        // Not named: refused (no policy).
        assert!(!scope("billing", &["shop"]));
        assert!(!scope("teams", &["team-*"]));
        // A policy that allows less does not restrict an allowed namespace.
        let all = vec![policy(&["shop"])];
        let s = Scope::new(&all, "shop", &none, &broker, "messaging", &names(&["shop"]));
        assert!(allows_everything(&s));
    }

    #[test]
    fn elsewhere_only_policies_allow() {
        let broker = BrokerRef {
            name: "kalahari".into(),
            namespace: Some("messaging".into()),
        };
        let none = BTreeMap::new();
        let all = vec![policy(&["shop"])];
        // A namespace not allowed by the broker: its policy, and only it.
        let s = Scope::new(
            &all,
            "shop",
            &none,
            &broker,
            "messaging",
            &names(&["team-*"]),
        );
        assert!(s.address("shop.orders").is_ok());
        assert!(s.address("billing.invoices").is_err());
        assert!(s.user("shop-api").is_ok());
        assert!(s.user("admin").is_err());
        assert!(s.grant("shop.orders", Permission::Consume).is_ok());
        assert!(s.grant("shop.orders", Permission::Manage).is_err());
        // No policy, nothing allowed by the broker (the default): refused.
        let s = Scope::new(&all, "billing", &none, &broker, "messaging", &[]);
        assert!(refuses_everything(&s));
        let s = Scope::new(
            &[],
            "billing",
            &none,
            &broker,
            "messaging",
            &names(&["team-*"]),
        );
        assert!(refuses_everything(&s));
    }

    #[test]
    fn label_selectors() {
        use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelectorRequirement;
        let labels = BTreeMap::from([("team".to_string(), "shop".to_string())]);
        let sel = LabelSelector {
            match_labels: Some(BTreeMap::from([("team".into(), "shop".into())])),
            match_expressions: Some(vec![LabelSelectorRequirement {
                key: "tier".into(),
                operator: "DoesNotExist".into(),
                values: None,
            }]),
        };
        assert!(selects(&sel, &labels));
        let other = BTreeMap::from([("team".to_string(), "billing".to_string())]);
        assert!(!selects(&sel, &other));
    }
}
