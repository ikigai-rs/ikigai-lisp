//! TEST ONLY: the bridge from this crate's core 0.5 unit-test kernel to `ikigai-fn` on core 0.4.
//!
//! WAITS FOR ikigai-fn's core 0.5 release (the core 0.5 cascade, wave 2). Until it publishes,
//! the unit tests in `lib.rs` keep the REAL `ikigai-fn` (a sibling module across a module
//! boundary) by running it in a core 0.4 kernel of its own, named by the dev-only alias
//! `ikigai-core-04`. Every exact binding of `ikigai_fn::space()` is bound in a core 0.5 space
//! under the same pattern, endpoint name and description, each forwarding to that core 0.4
//! kernel. What crosses is text: the request (verb, target and inline arguments), each
//! endpoint's description as the JSON both cores share, and the answer's bytes, media type
//! and expiry. No core type crosses. A caller's capability does not cross either: every
//! forwarded request is issued as root on the core 0.4 side (`ikigai-fn` checks none), and
//! this crate's access rules are pinned by the tests on core 0.5. Remove this file, its
//! `mod` line in `lib.rs` and the alias in the manifest when ikigai-fn is on core 0.5.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use ikigai_core_04 as old;

/// Renders a core 0.4 description as the JSON the core 0.5 side reads back.
struct OldJsonRenderer;

impl old::MetaRenderer for OldJsonRenderer {
    fn render(
        &self,
        description: &old::Description,
        _target: &old::ReprType,
    ) -> old::Result<old::Representation> {
        Ok(old::Representation::new(
            old::ReprType::new("application/json"),
            serde_json::to_vec(description).expect("serialize description"),
        ))
    }
}

/// Every exact binding of `ikigai_fn::space()`, as a core 0.5 space forwarding to one core
/// 0.4 kernel over it. (Its one template, `urn:demo:echo/{message}`, no test here uses.)
pub(crate) fn fn_space() -> ikigai_core::EndpointSpace {
    let old_space = ikigai_fn::space();
    let entries = old::Space::entries(&old_space).expect("ikigai-fn enumerates its bindings");
    let kernel = Arc::new(old::Kernel::with_meta_renderer(
        Arc::new(old_space),
        Arc::new(OldJsonRenderer),
    ));
    let mut seen = HashSet::new();
    let mut space = ikigai_core::EndpointSpace::new();
    for entry in entries {
        if entry.pattern.contains('{') || !seen.insert(entry.pattern.clone()) {
            continue;
        }
        let target = old::Iri::parse(entry.pattern.as_str()).expect("an exact pattern");
        let meta = futures::executor::block_on(
            kernel.issue(
                old::Request::new(old::Verb::Meta, target)
                    .with_arg("as", old::ArgRef::Inline(b"application/json".to_vec())),
                &old::Capability::root(),
            ),
        )
        .expect("every bridged binding describes itself");
        let description: ikigai_core::Description =
            serde_json::from_slice(&meta.bytes).expect("a description both cores read");
        space = space.bind(
            ikigai_core::Exact::new(entry.pattern.clone()),
            Bridge {
                kernel: kernel.clone(),
                name: entry.endpoint,
                description,
            },
        );
    }
    space
}

struct Bridge {
    kernel: Arc<old::Kernel>,
    name: String,
    description: ikigai_core::Description,
}

/// The request as core 0.4 spells it: same verb and target, inline arguments.
fn request(inv: &ikigai_core::Invocation<'_>) -> ikigai_core::Result<old::Request> {
    let endpoint = |detail: String| ikigai_core::Error::Endpoint(detail);
    let verb: old::Verb =
        serde_json::from_value(serde_json::to_value(inv.request.verb).expect("serialize verb"))
            .map_err(|e| endpoint(format!("a verb core 0.4 lacks: {e}")))?;
    let target =
        old::Iri::parse(inv.request.target.as_str()).map_err(|e| endpoint(e.to_string()))?;
    let mut request = old::Request::new(verb, target);
    for (name, arg) in &inv.request.args {
        let ikigai_core::ArgRef::Inline(value) = arg else {
            return Err(endpoint(format!(
                "the bridge only carries inline arguments, not `{name}`"
            )));
        };
        request = request.with_arg(name, old::ArgRef::Inline(value.clone()));
    }
    Ok(request)
}

/// A core 0.4 error as core 0.5 spells it; a denial keeps its message.
fn error(e: old::Error) -> ikigai_core::Error {
    match e {
        old::Error::NotFound(detail) => ikigai_core::Error::NotFound(detail),
        old::Error::Denied(denial) => ikigai_core::Error::Denied(denial.message().into()),
        old::Error::InvalidArgument { name, detail } => {
            ikigai_core::Error::InvalidArgument { name, detail }
        }
        old::Error::MissingArgument(name) => ikigai_core::Error::MissingArgument(name),
        other => ikigai_core::Error::Endpoint(other.to_string()),
    }
}

#[async_trait]
impl ikigai_core::Endpoint for Bridge {
    async fn invoke(
        &self,
        inv: &ikigai_core::Invocation<'_>,
    ) -> ikigai_core::Result<ikigai_core::Representation> {
        let answer = self
            .kernel
            .issue(request(inv)?, &old::Capability::root())
            .await
            .map_err(error)?;
        let mut repr_type = ikigai_core::ReprType::new(answer.repr_type.media_type.as_str());
        for (key, value) in &answer.repr_type.params {
            repr_type = repr_type.with_param(key, value);
        }
        let mut out = ikigai_core::Representation::new(repr_type, answer.bytes);
        out.expiry =
            serde_json::from_value(serde_json::to_value(answer.expiry).expect("serialize expiry"))
                .expect("an expiry both cores read");
        Ok(out)
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn describe(&self) -> ikigai_core::Description {
        self.description.clone()
    }
}
