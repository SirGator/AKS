use aks_domain::{validate_name, Error, Operation, Principal, Representation, Result};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct AccessPolicy {
    principals: BTreeMap<String, Grant>,
    pub(super) legacy_artifact_ids: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    data: Option<Vec<Representation>>,
    operations: Option<Vec<Operation>>,
    scope: Option<Scope>,
    learning: Option<Vec<Learning>>,
    transmission: Option<Vec<Representation>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    namespaces: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Learning {
    Simulate,
    Apply,
    Reset,
}

impl AccessPolicy {
    pub(super) fn load(path: &Path) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        let policy: Self = serde_json::from_slice(&fs::read(path)?)?;
        for (id, grant) in &policy.principals {
            if !matches!(id.as_str(), "owner" | "local-ai" | "cloud-ai" | "reader") {
                return Err(format!("Unknown AKS access policy principal: {id}").into());
            }
            if let Some(scope) = &grant.scope {
                for namespace in &scope.namespaces {
                    validate_name(namespace)?;
                }
            }
        }
        Ok(policy)
    }

    pub(super) fn authorize_scope(&self, principal: &Principal) -> Result<()> {
        if self
            .principals
            .get(&principal.id)
            .and_then(|grant| grant.scope.as_ref())
            .is_some_and(|scope| !scope.namespaces.contains(&principal.namespace))
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    pub(super) fn authorize(
        &self,
        principal: &Principal,
        operation: Operation,
        data: &[Representation],
        transmission: &[Representation],
        learning: Option<Learning>,
    ) -> Result<()> {
        let Some(grant) = self.principals.get(&principal.id) else {
            return Ok(());
        };
        if grant
            .operations
            .as_ref()
            .is_some_and(|allowed| !allowed.contains(&operation))
            || grant
                .data
                .as_ref()
                .is_some_and(|allowed| data.iter().any(|rep| !allowed.contains(rep)))
            || grant
                .transmission
                .as_ref()
                .is_some_and(|allowed| transmission.iter().any(|rep| !allowed.contains(rep)))
            || grant
                .learning
                .as_ref()
                .zip(learning)
                .is_some_and(|(allowed, action)| !allowed.contains(&action))
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
}
