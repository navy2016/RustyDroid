use rd_apk::axml::{AttrValue, XmlElement};
use rustls::pki_types::{pem::PemObject, CertificateDer};
use rustls::RootCertStore;

use crate::err::{not_implemented, Throwable, VmExit};
use crate::{Engine, Value};

const POLICY: &str = "Landroid/security/NetworkSecurityPolicy;";
const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_CERT_BYTES: u64 = 256 * 1024;
const MAX_TRUST_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
enum Anchor {
    System,
    Resource(u32),
}

#[derive(Clone, Debug)]
struct Rules {
    cleartext: bool,
    anchors: Vec<Anchor>,
}

struct Domain {
    name: String,
    subdomains: bool,
    rules: Rules,
}

struct Config {
    base: Rules,
    domains: Vec<Domain>,
}

fn invalid(message: impl Into<String>) -> VmExit {
    Throwable::new("Ljava/lang/IllegalArgumentException;", message).into()
}

fn unsupported(message: impl Into<String>) -> VmExit {
    not_implemented(format!("networkSecurityConfig: {}", message.into())).into()
}

fn attributes(node: &XmlElement, allowed: &[&str]) -> Result<(), VmExit> {
    for (index, attr) in node.attrs.iter().enumerate() {
        if attr.ns.is_some() || !allowed.contains(&attr.name.as_str()) {
            return Err(unsupported(format!(
                "{} attribute {}",
                node.name, attr.name
            )));
        }
        if node.attrs[..index].iter().any(|a| a.name == attr.name) {
            return Err(invalid("duplicate network security attribute"));
        }
    }
    if node.name != "domain" && node.text.as_ref().is_some_and(|s| !s.trim().is_empty()) {
        return Err(invalid("unexpected network security text"));
    }
    Ok(())
}

fn boolean(node: &XmlElement, name: &str, default: bool) -> Result<bool, VmExit> {
    match node.attr(name).map(|a| &a.value) {
        None => Ok(default),
        Some(AttrValue::Bool(value)) => Ok(*value),
        Some(AttrValue::String(value)) if value == "true" => Ok(true),
        Some(AttrValue::String(value)) if value == "false" => Ok(false),
        _ => Err(invalid(format!("{name} requires a literal boolean"))),
    }
}

fn valid_domain(name: &str) -> bool {
    if name.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    name.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn rules(node: &XmlElement, parent: &Rules) -> Result<Rules, VmExit> {
    attributes(node, &["cleartextTrafficPermitted"])?;
    let mut result = parent.clone();
    result.cleartext = boolean(node, "cleartextTrafficPermitted", parent.cleartext)?;
    let mut anchors = node.children_named("trust-anchors");
    if let Some(anchors_node) = anchors.next() {
        if anchors.next().is_some() {
            return Err(invalid("duplicate trust-anchors"));
        }
        attributes(anchors_node, &[])?;
        if anchors_node.children.is_empty() || anchors_node.children.len() > 16 {
            return Err(invalid("trust-anchors requires 1..16 certificate sources"));
        }
        result.anchors.clear();
        for cert in &anchors_node.children {
            if cert.name != "certificates" {
                return Err(unsupported(format!("trust-anchors child {}", cert.name)));
            }
            attributes(cert, &["src", "overridePins"])?;
            if !cert.children.is_empty() {
                return Err(invalid("certificates must be empty"));
            }
            if boolean(cert, "overridePins", false)? {
                return Err(unsupported("overridePins=true"));
            }
            let source = match cert.attr("src").map(|a| &a.value) {
                Some(AttrValue::String(src)) if src == "system" => Anchor::System,
                Some(AttrValue::String(src)) if src == "user" => {
                    return Err(unsupported("user certificate store"));
                }
                Some(AttrValue::Reference(id)) => Anchor::Resource(*id),
                _ => return Err(invalid("certificate src must be system or @raw")),
            };
            result.anchors.push(source);
        }
    }
    Ok(result)
}

impl Config {
    fn parse(root: &XmlElement, cleartext: bool) -> Result<Self, VmExit> {
        if root.name != "network-security-config" {
            return Err(invalid("expected network-security-config"));
        }
        let mut pending = vec![(root, 0)];
        let mut count = 0;
        while let Some((node, depth)) = pending.pop() {
            count += 1;
            if count > 128 || depth > 8 {
                return Err(invalid("network security config exceeds node/depth limit"));
            }
            pending.extend(node.children.iter().map(|child| (child, depth + 1)));
        }
        attributes(root, &[])?;
        let mut config = Self {
            base: Rules {
                cleartext,
                anchors: vec![Anchor::System],
            },
            domains: Vec::new(),
        };
        let mut bases = root.children_named("base-config");
        if let Some(base) = bases.next() {
            if bases.next().is_some() {
                return Err(invalid("duplicate base-config"));
            }
            config.base = rules(base, &config.base)?;
            for child in &base.children {
                if child.name != "trust-anchors" {
                    return Err(unsupported(format!("base-config child {}", child.name)));
                }
            }
        }
        for child in &root.children {
            match child.name.as_str() {
                "base-config" => {}
                "domain-config" => config.add_domain(child, &config.base.clone())?,
                _ => return Err(unsupported(format!("element {}", child.name))),
            }
        }
        Ok(config)
    }

    fn add_domain(&mut self, node: &XmlElement, parent: &Rules) -> Result<(), VmExit> {
        let current = rules(node, parent)?;
        if node.children_named("domain").next().is_none() {
            return Err(invalid("domain-config requires a domain"));
        }
        for child in &node.children {
            match child.name.as_str() {
                "domain" => {
                    attributes(child, &["includeSubdomains"])?;
                    if !child.children.is_empty() {
                        return Err(invalid("domain must contain only its name"));
                    }
                    let name = child
                        .text
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    if name.is_empty() || name.len() > 253 || !valid_domain(&name) {
                        return Err(invalid("domain requires an ASCII DNS name or IPv4 address"));
                    }
                    if self.domains.iter().any(|domain| domain.name == name) {
                        return Err(invalid("duplicate network security domain"));
                    }
                    self.domains.push(Domain {
                        name,
                        subdomains: boolean(child, "includeSubdomains", false)?,
                        rules: current.clone(),
                    });
                }
                "trust-anchors" => {}
                "domain-config" => self.add_domain(child, &current)?,
                _ => return Err(unsupported(format!("domain-config child {}", child.name))),
            }
        }
        Ok(())
    }

    fn for_host(&self, host: &str) -> &Rules {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.domains
            .iter()
            .filter(|domain| {
                domain.name == host
                    || domain.subdomains
                        && host
                            .strip_suffix(&domain.name)
                            .is_some_and(|prefix| prefix.ends_with('.'))
            })
            .max_by_key(|domain| domain.name.len())
            .map_or(&self.base, |domain| &domain.rules)
    }
}

fn resource(vm: &Engine, mut id: u32, kind: &str, limit: u64) -> Result<Vec<u8>, VmExit> {
    let apk = vm
        .fw
        .resources
        .as_ref()
        .ok_or_else(|| invalid("no APK resources"))?;
    let arsc = apk
        .arsc
        .as_ref()
        .ok_or_else(|| invalid("no resource table"))?;
    for _ in 0..8 {
        let name = arsc
            .resolve_name(id)
            .ok_or_else(|| invalid("unknown security resource"))?;
        if !name.starts_with(&format!("@{kind}/")) {
            return Err(invalid(format!("security resource must be @{kind}")));
        }
        let entries = arsc
            .package_for(id)
            .and_then(|p| p.entries_for(id))
            .ok_or_else(|| invalid("missing security resource"))?;
        for entry in entries.iter() {
            let mut qualifiers = entry.config.clone();
            qualifiers.api_level = None;
            qualifiers.density = qualifiers.density.filter(|density| *density != 0);
            if qualifiers != Default::default() {
                return Err(unsupported("resource qualifiers other than SDK version"));
            }
        }
        let selected = entries
            .iter()
            .filter(|entry| u32::from(entry.config.api_level.unwrap_or(0)) <= vm.runtime_sdk)
            .max_by_key(|entry| entry.config.api_level.unwrap_or(0))
            .ok_or_else(|| invalid("security resource unavailable for runtime SDK"))?;
        if selected.data_type == 1 {
            id = selected.data;
            continue;
        }
        let version = selected
            .config
            .api_level
            .filter(|level| *level != 0)
            .map_or_else(String::new, |level| format!("-v{level}"));
        let directory = format!("res/{kind}{version}/");
        let path = selected
            .string
            .as_deref()
            .filter(|_| selected.data_type == 3)
            .filter(|path| {
                path.strip_prefix(&directory).is_some_and(|name| {
                    !name.is_empty()
                        && !name.contains('/')
                        && !name.contains('\\')
                        && name != "."
                        && name != ".."
                })
            })
            .ok_or_else(|| invalid("security resource is not an APK file of the declared type"))?;
        let mut matches = apk.zip.entries().iter().filter(|entry| entry.name == path);
        let entry = matches
            .next()
            .ok_or_else(|| invalid("security resource file missing"))?;
        if matches.next().is_some() {
            return Err(invalid("duplicate security resource entry"));
        }
        if entry.uncompressed_size > limit || entry.compressed_size > limit {
            return Err(invalid("security resource exceeds size limit"));
        }
        return apk
            .zip
            .read_entry(entry)
            .map_err(|error| invalid(error.to_string()));
    }
    Err(invalid("security resource alias cycle/depth exceeded"))
}

fn load(vm: &Engine) -> Result<Option<Config>, VmExit> {
    let Some(id) = vm
        .fw
        .resources
        .as_ref()
        .and_then(|apk| apk.manifest.application.network_security_config_res)
    else {
        return Ok(None);
    };
    let bytes = resource(vm, id, "xml", MAX_CONFIG_BYTES)?;
    let doc = rd_apk::axml::parse(&bytes).map_err(|error| invalid(error.to_string()))?;
    Ok(Some(Config::parse(&doc.root, vm.target_sdk < 28)?))
}

pub(crate) fn cleartext_permitted(vm: &Engine, host: Option<&str>) -> Result<bool, VmExit> {
    let override_value = match vm
        .statics
        .get(&(POLICY.into(), "rd_libcore_cleartext".into()))
    {
        Some(Value::Int(value)) => Some(*value != 0),
        _ => None,
    };
    let permitted = if let Some(config) = load(vm)? {
        host.map_or(config.base.cleartext, |host| {
            config.for_host(host).cleartext
        })
    } else {
        vm.fw.resources.as_ref().is_none_or(|apk| {
            apk.manifest
                .application
                .uses_cleartext_traffic
                .unwrap_or(vm.target_sdk < 28)
        })
    };
    Ok(permitted && override_value.unwrap_or(true))
}

pub(crate) fn tls_roots(vm: &Engine, host: &str) -> Result<Option<RootCertStore>, VmExit> {
    let Some(config) = load(vm)? else {
        return Ok(None);
    };
    let mut roots = RootCertStore::empty();
    let mut bytes_read = 0;
    let mut certificates = 0;
    for anchor in &config.for_host(host).anchors {
        match anchor {
            Anchor::System => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
            Anchor::Resource(id) => {
                let bytes = resource(vm, *id, "raw", MAX_CERT_BYTES)?;
                bytes_read += bytes.len();
                if bytes_read > MAX_TRUST_BYTES {
                    return Err(invalid("trust anchors exceed 1 MiB"));
                }
                let certs = if bytes.windows(11).any(|w| w == b"-----BEGIN ") {
                    CertificateDer::pem_slice_iter(&bytes)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|error| invalid(format!("invalid PEM trust anchor: {error}")))?
                } else {
                    vec![CertificateDer::from(bytes)]
                };
                if certs.is_empty() {
                    return Err(invalid("no certificates in trust anchor"));
                }
                certificates += certs.len();
                if certificates > 64 {
                    return Err(invalid("trust anchors exceed 64 certificates"));
                }
                for certificate in certs {
                    roots
                        .add(certificate)
                        .map_err(|error| invalid(format!("invalid trust anchor: {error}")))?;
                }
            }
        }
    }
    Ok(Some(roots))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rd_apk::axml::XmlAttribute;

    fn node(name: &str, attrs: &[(&str, AttrValue)], children: Vec<XmlElement>) -> XmlElement {
        XmlElement {
            name: name.into(),
            attrs: attrs
                .iter()
                .map(|(name, value)| XmlAttribute {
                    name: (*name).into(),
                    ns: None,
                    raw: None,
                    value: value.clone(),
                    res_id: None,
                })
                .collect(),
            children,
            text: None,
        }
    }

    fn domain(name: &str, subdomains: bool) -> XmlElement {
        let mut result = node(
            "domain",
            &[("includeSubdomains", AttrValue::Bool(subdomains))],
            vec![],
        );
        result.text = Some(name.into());
        result
    }

    #[test]
    fn domain_rules_inherit_and_match_longest_dns_boundary() {
        let xml = node(
            "network-security-config",
            &[],
            vec![
                node(
                    "domain-config",
                    &[("cleartextTrafficPermitted", AttrValue::Bool(true))],
                    vec![
                        domain("Example.test", true),
                        node(
                            "domain-config",
                            &[("cleartextTrafficPermitted", AttrValue::Bool(false))],
                            vec![domain("private.example.test", true)],
                        ),
                    ],
                ),
                node(
                    "base-config",
                    &[],
                    vec![node(
                        "trust-anchors",
                        &[],
                        vec![node(
                            "certificates",
                            &[("src", AttrValue::Reference(7))],
                            vec![],
                        )],
                    )],
                ),
            ],
        );
        let config = Config::parse(&xml, false).unwrap();
        for (host, expected) in [
            ("EXAMPLE.test.", true),
            ("a.example.test", true),
            ("badexample.test", false),
            ("private.example.test", false),
            ("a.private.example.test", false),
            ("example.test.attacker", false),
        ] {
            assert_eq!(config.for_host(host).cleartext, expected, "{host}");
            assert_eq!(config.for_host(host).anchors, vec![Anchor::Resource(7)]);
        }
        assert!(!config.base.cleartext);
        let invalid = node(
            "network-security-config",
            &[],
            vec![node(
                "domain-config",
                &[],
                vec![domain("bad-.example.test", false)],
            )],
        );
        assert!(Config::parse(&invalid, true).is_err());
    }

    #[test]
    fn network_security_rejects_unsupported_and_ambiguous_policies() {
        for child in [
            "debug-overrides",
            "pin-set",
            "certificateTransparency",
            "domain",
        ] {
            assert!(Config::parse(
                &node(
                    "network-security-config",
                    &[],
                    vec![node(child, &[], vec![])]
                ),
                true
            )
            .is_err());
        }
        let duplicate = node(
            "network-security-config",
            &[],
            vec![node(
                "domain-config",
                &[],
                vec![domain("same.test", false), domain("SAME.test", true)],
            )],
        );
        assert!(Config::parse(&duplicate, true).is_err());
        let attribute = node(
            "network-security-config",
            &[],
            vec![node(
                "base-config",
                &[("hstsEnforced", AttrValue::Bool(true))],
                vec![],
            )],
        );
        assert!(Config::parse(&attribute, true).is_err());
        for src in [
            AttrValue::String("user".into()),
            AttrValue::String("assets/root.pem".into()),
        ] {
            let xml = node(
                "network-security-config",
                &[],
                vec![node(
                    "base-config",
                    &[],
                    vec![node(
                        "trust-anchors",
                        &[],
                        vec![node("certificates", &[("src", src)], vec![])],
                    )],
                )],
            );
            assert!(Config::parse(&xml, true).is_err());
        }
        let mut nested = node("domain-config", &[], vec![domain("leaf.test", false)]);
        for _ in 0..9 {
            nested = node(
                "domain-config",
                &[],
                vec![domain("parent.test", false), nested],
            );
        }
        assert!(Config::parse(&node("network-security-config", &[], vec![nested]), true).is_err());
    }

    fn configured_apk() -> Option<rd_apk::Apk> {
        std::env::var_os("RD_NETWORK_SECURITY_APK")
            .map(std::path::PathBuf::from)
            .map(|path| rd_apk::Apk::open(&path).expect("configured test APK"))
    }

    #[test]
    fn network_security_resources_bind_manifest_rules_and_certificate_file() {
        let Some(apk) = configured_apk() else { return };
        assert!(apk
            .manifest
            .application
            .network_security_config_res
            .is_some());
        assert_eq!(apk.manifest.application.uses_cleartext_traffic, Some(true));
        let mut vm = Engine::new(vec![], crate::VmConfig::default());
        vm.set_resources(apk);
        vm.set_target_sdk(37);
        for (runtime_sdk, localhost_cleartext) in
            [(26, true), (30, true), (31, false), (37, false)]
        {
            vm.set_runtime_sdk(runtime_sdk);
            assert_eq!(
                cleartext_permitted(&vm, Some("localhost")).unwrap(),
                localhost_cleartext,
                "wrong network security resource for runtime SDK {runtime_sdk}"
            );
            assert_eq!(
                tls_roots(&vm, "localhost").unwrap().unwrap().roots.len(),
                1,
                "wrong trust-anchor resource for runtime SDK {runtime_sdk}"
            );
        }
        vm.set_runtime_sdk(37);
        assert!(!cleartext_permitted(&vm, Some("127.0.0.1")).unwrap());
        assert!(!cleartext_permitted(&vm, Some("127.0.0.2")).unwrap());
        assert!(!cleartext_permitted(&vm, Some("sub.localhost")).unwrap());
        assert!(!cleartext_permitted(&vm, Some("localhost.attacker")).unwrap());
        assert!(!cleartext_permitted(&vm, Some("example.test")).unwrap());
        let base_roots = tls_roots(&vm, "example.test").unwrap().unwrap();
        let localhost_roots = tls_roots(&vm, "localhost").unwrap().unwrap();
        let loopback_roots = tls_roots(&vm, "127.0.0.1").unwrap().unwrap();
        let mismatch_roots = tls_roots(&vm, "127.0.0.2").unwrap().unwrap();
        assert!(!base_roots.is_empty());
        assert_eq!(localhost_roots.roots.len(), 1);
        assert_eq!(loopback_roots.roots.len(), 1);
        assert_eq!(mismatch_roots.roots.len(), 1);
    }
}
