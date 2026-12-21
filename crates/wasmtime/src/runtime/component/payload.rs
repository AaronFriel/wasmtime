//! `ValPayload`: a dynamically typed `stream`/`future` element for hosts that only know the payload type at run time
//! (wRPC's dynamic codec forwards `stream<record>` and `stream<variant>` between components and the network).
//!
//! The element's type comes from the stream's own payload type, never from this Rust type: `typecheck` accepts any
//! payload, and the stream transmit code sizes and aligns each element from the payload's canonical ABI
//! (`futures_and_streams::lift` and `lower`). It is only meaningful as a `StreamReader`/`FutureReader` payload; using it in
//! a typed function signature fails at the first flat lift or lower.

use crate::ValRaw;
use crate::component::Val;
use crate::component::func::{Lift, LiftContext, Lower, LowerContext};
use crate::component::matching::InstanceType;
use crate::component::{ComponentType, WasmList};
use crate::prelude::*;
use core::mem::MaybeUninit;
use wasmtime_environ::component::{CanonicalAbiInfo, InterfaceType};

/// A stream or future element whose type is the stream's payload type, held as a [`Val`].
#[derive(Debug, Clone, PartialEq)]
pub struct ValPayload(pub Val);

impl ValPayload {
    /// Size and alignment of one element of payload type `ty`.
    pub(crate) fn abi(types: &wasmtime_environ::component::ComponentTypes, ty: &InterfaceType) -> (usize, u32) {
        let abi = types.canonical_abi(ty);
        (abi.size32 as usize, abi.align32)
    }
}

// SAFETY: `ABI` is never used to address memory for this type: the stream transmit code takes the size and alignment
// from the payload type (see the module documentation), and the flat lift and lower below refuse.
unsafe impl ComponentType for ValPayload {
    type Lower = ValRaw;
    const ABI: CanonicalAbiInfo = CanonicalAbiInfo::SCALAR1;

    fn typecheck(_ty: &InterfaceType, _types: &InstanceType<'_>) -> Result<()> {
        Ok(())
    }
}

unsafe impl Lower for ValPayload {
    fn linear_lower_to_flat<T>(&self, _: &mut LowerContext<'_, T>, _: InterfaceType, _: &mut MaybeUninit<Self::Lower>) -> Result<()> {
        bail!("`ValPayload` is only a stream or future element")
    }

    fn linear_lower_to_memory<T>(&self, cx: &mut LowerContext<'_, T>, ty: InterfaceType, offset: usize) -> Result<()> {
        self.0.store(cx, ty, offset)
    }

    fn linear_store_list_to_memory<T>(cx: &mut LowerContext<'_, T>, ty: InterfaceType, mut offset: usize, items: &[Self]) -> Result<()> {
        let (size, _) = Self::abi(cx.types, &ty);
        for item in items {
            item.0.store(cx, ty, offset)?;
            offset += size;
        }
        Ok(())
    }
}

unsafe impl Lift for ValPayload {
    fn linear_lift_from_flat(_: &mut LiftContext<'_>, _: InterfaceType, _: &Self::Lower) -> Result<Self> {
        bail!("`ValPayload` is only a stream or future element")
    }

    fn linear_lift_from_memory(cx: &mut LiftContext<'_>, ty: InterfaceType, bytes: &[u8]) -> Result<Self> {
        Ok(Self(Val::load(cx, ty, bytes)?))
    }

    fn linear_lift_into_from_memory(_: &mut LiftContext<'_>, _: &WasmList<Self>, _: &mut impl Extend<Self>) -> Result<()> {
        bail!("`ValPayload` lists are lifted by the stream transmit code")
    }
}
