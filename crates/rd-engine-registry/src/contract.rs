//! Engine boundary: real opt-in routes plus the explicit unavailable contract.

use crate::{EngineDescriptor, Registry};
use rd_apk::{RdError, RdResult};

#[derive(Debug, Clone, Copy)]
pub struct Artifact<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct EngineEvent<'a> {
    pub name: &'a str,
    pub payload: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct EngineSyscall<'a> {
    pub name: &'a str,
    pub args: &'a [u64],
}

pub trait EngineAdapter {
    type Process;
    fn descriptor(&self) -> &EngineDescriptor;
    fn parse(&self, artifact: Artifact<'_>) -> RdResult<Self::Process>;
    fn event(&self, process: &mut Self::Process, event: EngineEvent<'_>) -> RdResult<()>;
    fn syscall(&self, process: &mut Self::Process, call: EngineSyscall<'_>) -> RdResult<()>;
}

#[derive(Debug)]
pub struct UnavailableAdapter<'a> {
    descriptor: &'a EngineDescriptor,
    disabled_modules: Vec<String>,
}

impl Registry {
    pub fn adapter(&self, id: &str) -> RdResult<Adapter<'_>> {
        let descriptor = self.get(id)?;
        #[cfg(feature = "react-native-execution")]
        if crate::react_native_execution_available(id) {
            return Ok(Adapter::ReactNative(descriptor));
        }
        #[cfg(feature = "native-execution")]
        if crate::native_execution_available(id) {
            return Ok(Adapter::Native(descriptor));
        }
        #[cfg(feature = "wasm-execution")]
        if crate::wasm_execution_available(id) {
            return Ok(Adapter::Wasm(descriptor));
        }
        Ok(Adapter::Unavailable(UnavailableAdapter {
            descriptor,
            disabled_modules: self.info(descriptor)?.disabled_modules,
        }))
    }
}

impl UnavailableAdapter<'_> {
    fn error(&self, operation: &str) -> RdError {
        let descriptor = self.descriptor;
        let gates = if self.disabled_modules.is_empty() {
            "features selected, but no executing registry adapter is implemented".into()
        } else {
            format!(
                "disabled modules: {}; enabling them does not implement a runtime",
                self.disabled_modules.join(", ")
            )
        };
        RdError::new(
            "NOT_IMPLEMENTED",
            format!(
                "engine {}: {operation} unavailable ({gates}); no process was created",
                descriptor.id
            ),
            &descriptor.modules[0],
        )
        .with_suggestion(format!(
            "see docs/engine-registry.md; planned/existing route: {}; existing DEX subset uses rd vm/app, not this adapter",
            descriptor.adapter_crate
        ))
    }
}

impl EngineAdapter for UnavailableAdapter<'_> {
    type Process = ();

    fn descriptor(&self) -> &EngineDescriptor {
        self.descriptor
    }

    fn parse(&self, _artifact: Artifact<'_>) -> RdResult<Self::Process> {
        Err(self.error("parse"))
    }

    fn event(&self, _process: &mut Self::Process, _event: EngineEvent<'_>) -> RdResult<()> {
        Err(self.error("event"))
    }

    fn syscall(&self, _process: &mut Self::Process, _call: EngineSyscall<'_>) -> RdResult<()> {
        Err(self.error("syscall"))
    }
}

#[derive(Debug)]
pub enum Adapter<'a> {
    Unavailable(UnavailableAdapter<'a>),
    #[cfg(feature = "react-native-execution")]
    ReactNative(&'a EngineDescriptor),
    #[cfg(feature = "native-execution")]
    Native(&'a EngineDescriptor),
    #[cfg(feature = "wasm-execution")]
    Wasm(&'a EngineDescriptor),
}

#[derive(Debug)]
pub enum AdapterProcess {
    Unavailable,
    #[cfg(feature = "react-native-execution")]
    ReactNative(Box<crate::react_native_execution::ReactNativeProcess>),
    #[cfg(feature = "native-execution")]
    Native(Box<crate::native_execution::NativeProcess>),
    #[cfg(feature = "wasm-execution")]
    Wasm(Box<crate::wasm_execution::WasmProcess>),
}

impl AdapterProcess {
    pub fn report(&self) -> RdResult<serde_report::Report> {
        match self {
            Self::Unavailable => Err(RdError::new(
                "NOT_IMPLEMENTED",
                "no process exists",
                crate::MODULE_ID,
            )),
            #[cfg(feature = "react-native-execution")]
            Self::ReactNative(process) => Ok(process.report()),
            #[cfg(feature = "native-execution")]
            Self::Native(process) => Ok(process.report()),
            #[cfg(feature = "wasm-execution")]
            Self::Wasm(process) => Ok(process.report()),
        }
    }
}

#[cfg(any(
    feature = "native-execution",
    feature = "wasm-execution",
    feature = "react-native-execution"
))]
mod serde_report {
    pub type Report = serde_json::Value;
}
#[cfg(not(any(
    feature = "native-execution",
    feature = "wasm-execution",
    feature = "react-native-execution"
)))]
mod serde_report {
    pub type Report = ();
}

impl EngineAdapter for Adapter<'_> {
    type Process = AdapterProcess;

    fn descriptor(&self) -> &EngineDescriptor {
        match self {
            Self::Unavailable(adapter) => adapter.descriptor(),
            #[cfg(feature = "react-native-execution")]
            Self::ReactNative(descriptor) => descriptor,
            #[cfg(feature = "native-execution")]
            Self::Native(descriptor) => descriptor,
            #[cfg(feature = "wasm-execution")]
            Self::Wasm(descriptor) => descriptor,
        }
    }

    fn parse(&self, artifact: Artifact<'_>) -> RdResult<Self::Process> {
        match self {
            Self::Unavailable(adapter) => adapter
                .parse(artifact)
                .map(|()| AdapterProcess::Unavailable),
            #[cfg(feature = "react-native-execution")]
            Self::ReactNative(_) => crate::ReactNativeProcess::parse(artifact)
                .map(|process| AdapterProcess::ReactNative(Box::new(process))),
            #[cfg(feature = "native-execution")]
            Self::Native(descriptor) => {
                crate::native_execution::NativeProcess::parse(&descriptor.id, artifact)
                    .map(|process| AdapterProcess::Native(Box::new(process)))
            }
            #[cfg(feature = "wasm-execution")]
            Self::Wasm(_) => crate::wasm_execution::WasmProcess::parse(artifact)
                .map(|process| AdapterProcess::Wasm(Box::new(process))),
        }
    }

    fn event(&self, process: &mut Self::Process, event: EngineEvent<'_>) -> RdResult<()> {
        let _ = process;
        match self {
            Self::Unavailable(adapter) => adapter.event(&mut (), event),
            #[cfg(feature = "react-native-execution")]
            Self::ReactNative(descriptor) => match process {
                AdapterProcess::ReactNative(process) if process.engine_id() == descriptor.id => {
                    process.event(event)
                }
                _ => Err(invalid_process(descriptor)),
            },
            #[cfg(feature = "native-execution")]
            Self::Native(descriptor) => match process {
                AdapterProcess::Native(process) if process.engine_id() == descriptor.id => {
                    process.event(event)
                }
                _ => Err(invalid_process(descriptor)),
            },
            #[cfg(feature = "wasm-execution")]
            Self::Wasm(descriptor) => match process {
                AdapterProcess::Wasm(process) => process.event(event),
                _ => Err(invalid_process(descriptor)),
            },
        }
    }

    fn syscall(&self, process: &mut Self::Process, call: EngineSyscall<'_>) -> RdResult<()> {
        let _ = process;
        match self {
            Self::Unavailable(adapter) => adapter.syscall(&mut (), call),
            #[cfg(feature = "react-native-execution")]
            Self::ReactNative(descriptor) => match process {
                AdapterProcess::ReactNative(process) if process.engine_id() == descriptor.id => {
                    process.syscall(call)
                }
                _ => Err(invalid_process(descriptor)),
            },
            #[cfg(feature = "native-execution")]
            Self::Native(descriptor) => match process {
                AdapterProcess::Native(process) if process.engine_id() == descriptor.id => {
                    process.syscall(call)
                }
                _ => Err(invalid_process(descriptor)),
            },
            #[cfg(feature = "wasm-execution")]
            Self::Wasm(descriptor) => match process {
                AdapterProcess::Wasm(process) => process.syscall(call),
                _ => Err(invalid_process(descriptor)),
            },
        }
    }
}

#[cfg(any(
    feature = "native-execution",
    feature = "wasm-execution",
    feature = "react-native-execution"
))]
fn invalid_process(descriptor: &EngineDescriptor) -> RdError {
    RdError::new(
        "INVALID_PROCESS",
        "process/engine mismatch",
        &descriptor.modules[0],
    )
    .with_suggestion("pass the process returned by parse on this same engine adapter")
}
