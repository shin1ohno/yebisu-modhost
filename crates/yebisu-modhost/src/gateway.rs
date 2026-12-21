//! The mod's A13 gateway calls (`run`, `setAgentOrder`, `openOverlay`,
//! `closeOverlay`, `notify`) routed through the runner core. Attached, a call
//! becomes a GatewayRequest to the renderer; offline there is no operating
//! connection, so every call fails with the explicit `no_operating_connection`,
//! as A13 requires, instead of an ad-hoc error.
use crate::connection::Connection;
use gpui_shell::{HostArguments, HostError, HostModule, HostValue};
use std::{cell::RefCell, rc::Rc};
use yebisu_mod_wire::GatewayOperation;

/// A wire enum's snake_case name, e.g. `no_operating_connection`.
pub fn wire_name<T: serde::Serialize + std::fmt::Debug>(value: T) -> String {
    match serde_json::to_value(&value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => format!("{value:?}"),
    }
}

fn strings(args: &HostArguments, index: usize) -> Result<Vec<String>, HostError> {
    match args.value(index)? {
        HostValue::Array(items) => items
            .iter()
            .map(|v| match v {
                HostValue::Str(s) => Ok(s.clone()),
                _ => Err(HostError::new("expected a list of strings")),
            })
            .collect(),
        _ => Err(HostError::new("expected a list of strings")),
    }
}

/// Map each call's arguments to a wire operation where the shapes agree.
/// `run`'s herdr-app arguments are a JSON object while the wire carries a
/// string list, and `openOverlay` / `notify` describe a mod or layout rather
/// than a wire Overlay; those mappings belong to the interactive adapter.
fn operation(name: &str, args: &HostArguments) -> Result<Option<GatewayOperation>, HostError> {
    Ok(match name {
        "setAgentOrder" => Some(GatewayOperation::SetAgentOrder {
            agents: strings(args, 0)?,
        }),
        "closeOverlay" => Some(GatewayOperation::CloseOverlay {
            overlay_id: args.string(0)?.to_owned(),
        }),
        "run" => match args.get(1) {
            None | Some(HostValue::Null) => Some(GatewayOperation::Run {
                command: args.string(0)?.to_owned(),
                args: vec![],
            }),
            Some(_) => None,
        },
        _ => None,
    })
}

pub fn install(mut module: HostModule, connection: Rc<RefCell<Connection>>) -> HostModule {
    for name in [
        "run",
        "setAgentOrder",
        "openOverlay",
        "closeOverlay",
        "notify",
    ] {
        let connection = connection.clone();
        module = module.function(name, move |args| {
            let operation = operation(name, args)?;
            connection
                .borrow_mut()
                .gateway(operation)
                .map(|()| HostValue::Null)
                .map_err(|failure| HostError::new(format!("{name}: {}", wire_name(failure))))
        });
    }
    module
}
