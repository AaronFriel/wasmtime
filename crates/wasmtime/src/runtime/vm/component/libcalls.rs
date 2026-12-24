//! Implementation of string transcoding required by the component model.

use crate::bail_bug;
use crate::component::Instance;
#[cfg(feature = "component-model-async")]
use crate::component::concurrent::WaitResult;
use crate::prelude::*;
#[cfg(feature = "component-model-async")]
use crate::runtime::component::concurrent::{ResourcePair, ResumeThread, SuspensionTarget};
use crate::runtime::vm::component::{ComponentInstance, VMComponentContext};
#[cfg(feature = "gc")]
use crate::runtime::vm::component::TypedResourceIndex;
use crate::runtime::vm::{HostResultHasUnwindSentinel, VMStore, VmSafe};
use core::cell::Cell;
use core::ptr::NonNull;
use core::slice;
use wasmtime_environ::component::*;

const UTF16_TAG: usize = Transcode::UTF16_TO_COMPACT_PROBABLY_UTF16_TAG as usize;

macro_rules! signature {
    (@ty size) => (usize);
    (@ty ptr_u8) => (*mut u8);
    (@ty ptr_size) => (*mut usize);
    (@ty u8) => (u8);
    (@ty u32) => (u32);
    (@ty u64) => (u64);
    (@ty bool) => (bool);
    (@ty vmctx) => (NonNull<VMComponentContext>);
}

/// Defines a `VMComponentBuiltins` structure which contains any builtins such
/// as resource-related intrinsics.
macro_rules! define_builtins {
    (
        $(
            $( #[$attr:meta] )*
            $name:ident( $( $pname:ident: $param:ident ),* ) $( -> $result:ident )?;
        )*
    ) => {
        /// An array that stores addresses of builtin functions. We translate code
        /// to use indirect calls. This way, we don't have to patch the code.
        #[repr(C)]
        pub struct VMComponentBuiltins {
            $(
                $name: unsafe extern "C" fn(
                    $(signature!(@ty $param),)*
                ) $( -> signature!(@ty $result))?,
            )*
        }

        // SAFETY: the above structure is repr(C) and only contains `VmSafe`
        // fields.
        unsafe impl VmSafe for VMComponentBuiltins {}

        impl VMComponentBuiltins {
            pub const INIT: VMComponentBuiltins = VMComponentBuiltins {
                $($name: trampolines::$name,)*
            };

            /// Helper to call `expose_provenance()` on all contained pointers.
            ///
            /// This is required to be called at least once before entering wasm
            /// to inform the compiler that these function pointers may all be
            /// loaded/stored and used on the "other end" to reacquire
            /// provenance in Pulley. Pulley models hostcalls with a host
            /// pointer as the first parameter that's a function pointer under
            /// the hood, and this call ensures that the use of the function
            /// pointer is considered valid.
            pub fn expose_provenance(&self) -> NonNull<Self>{
                $(
                    (self.$name as *mut u8).expose_provenance();
                )*
                NonNull::from(self)
            }
        }
    };
}

wasmtime_environ::foreach_builtin_component_function!(define_builtins);

/// Submodule with macro-generated constants which are the actual libcall
/// transcoders that are invoked by Cranelift. These functions have a specific
/// ABI defined by the macro itself and will defer to the actual bodies of each
/// implementation following this submodule.
mod trampolines {
    use super::{ComponentInstance, VMComponentContext};
    use core::ptr::NonNull;

    macro_rules! shims {
        (
            $(
                $( #[cfg($attr:meta)] )?
                $name:ident( vmctx: vmctx $(, $pname:ident: $param:ident )* ) $( -> $result:ident )?;
            )*
        ) => (
            $(
                #[allow(unused_variables, reason = "macro-generated")]
                pub unsafe extern "C" fn $name(
                    vmctx: NonNull<VMComponentContext>
                    $(,$pname : signature!(@ty $param))*
                ) $( -> signature!(@ty $result))? {
                    $(#[cfg($attr)])?
                    {
                        $(shims!(@validate_param $pname $param);)*

                        let ret = unsafe {
                            ComponentInstance::enter_host_from_wasm(vmctx, |store, instance| {
                                shims!(@invoke $name(store, instance,) $($pname)*)
                            })
                        };
                        shims!(@convert_ret ret $($pname: $param)*)
                    }
                    $(
                        #[cfg(not($attr))]
                        {
                            let _ = vmctx;
                            unreachable!();
                        }
                    )?
                }
            )*
        );

        // Helper macro to convert a 2-tuple automatically when the last
        // parameter is a `ptr_size` argument.
        (@convert_ret $ret:ident) => ($ret);
        (@convert_ret $ret:ident $retptr:ident: ptr_size) => ({
            let (a, b) = $ret;
            unsafe {
                *$retptr = b;
            }
            a
        });
        (@convert_ret $ret:ident $name:ident: $ty:ident $($rest:tt)*) => (
            shims!(@convert_ret $ret $($rest)*)
        );

        (@validate_param $arg:ident $ty:ident) => ();

        // Helper macro to invoke `$m` with all of the tokens passed except for
        // any argument named `ret2`
        (@invoke $m:ident ($($args:tt)*)) => (super::$m($($args)*));

        // ignore `ret2`-named arguments
        (@invoke $m:ident ($($args:tt)*) ret2 $($rest:tt)*) => (
            shims!(@invoke $m ($($args)*) $($rest)*)
        );

        // move all other arguments into the `$args` list
        (@invoke $m:ident ($($args:tt)*) $param:ident $($rest:tt)*) => (
            shims!(@invoke $m ($($args)* $param,) $($rest)*)
        );
    }

    wasmtime_environ::foreach_builtin_component_function!(shims);
}

/// The source and destination of a transcode: `src.2` units at the byte offset
/// `src.1` of the runtime memory `src.0`, and `dst.2` units at the byte offset
/// `dst.1` of the runtime memory `dst.0`, which the transcode writes.
///
/// # Safety
///
/// `S` and `D` must be valid for every bit pattern, such as plain integer
/// types, as the bytes of the memories are viewed as them.
unsafe fn buffers<'a, S, D>(
    store: &'a mut dyn VMStore,
    instance: Instance,
    (from, src, src_len): (u32, usize, usize),
    (to, dst, dst_len): (u32, usize, usize),
) -> Result<(&'a [S], &'a mut [D])> {
    let range = |offset: usize, len: usize, size: usize| {
        Some(offset..offset.checked_add(len.checked_mul(size)?)?)
    };
    let from = RuntimeMemoryIndex::from_u32(from);
    let to = RuntimeMemoryIndex::from_u32(to);

    // Bounds, alignment and disjointness should already be guaranteed by the
    // canonical ABI and our adapter modules, but double-check here to be
    // extra-sure: nothing below is sound otherwise.
    let component = instance.id().get(store);
    let (Some(from), Some(to)) = (
        component.runtime_memory_handle(from),
        component.runtime_memory_handle(to),
    ) else {
        bail_bug!("transcode with an uninitialized memory");
    };
    let src =
        range(src, src_len, size_of::<S>()).and_then(|range| from.data_in_store(store).get(range));
    let Some(src) = src.map(|src| src.as_ptr_range()) else {
        bail_bug!("out-of-bounds transcode source");
    };
    let dst = range(dst, dst_len, size_of::<D>())
        .and_then(|range| to.internal_data_range_mut(store, range).ok());
    let Some(dst) = dst.map(|dst| dst.as_mut_ptr_range()) else {
        bail_bug!("out-of-bounds transcode destination");
    };
    if !src.start.cast::<S>().is_aligned() || !dst.start.cast::<D>().is_aligned() {
        bail_bug!("unaligned transcode buffer");
    }
    // The adapter allocates the destination with a fresh `realloc` of the
    // destination component, so it cannot overlap the source.
    if src.start < dst.end.cast_const() && dst.start.cast_const() < src.end {
        bail_bug!("overlapping transcode buffers");
    }

    // SAFETY: both ranges are in bounds of memories that the store owns, which
    // it borrows for `'a`. They are aligned and disjoint, as checked above, and
    // `S` and `D` are valid for any bytes in them, per our contract.
    unsafe {
        Ok((
            slice::from_raw_parts(src.start.cast::<S>(), src_len),
            slice::from_raw_parts_mut(dst.start.cast::<D>(), dst_len),
        ))
    }
}

/// Converts a utf8 string to a utf8 string.
///
/// The length provided is length of both the source and the destination
/// buffers. No value is returned other than whether an invalid string was
/// found.
fn utf8_to_utf8(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<()> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u8, u8>(store, instance, (from, src, len), (to, dst, len)) }?;
    log::trace!("utf8-to-utf8 {len}");
    let src = core::str::from_utf8(src).map_err(|_| format_err!("invalid utf8 encoding"))?;
    dst.copy_from_slice(src.as_bytes());
    Ok(())
}

/// Converts a utf16 string to a utf16 string.
///
/// The length provided is length of both the source and the destination
/// buffers. No value is returned other than whether an invalid string was
/// found.
fn utf16_to_utf16(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<()> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u16, u16>(store, instance, (from, src, len), (to, dst, len)) }?;
    log::trace!("utf16-to-utf16 {len}");
    run_utf16_to_utf16(src, dst)?;
    Ok(())
}

/// Transcodes utf16 to itself, returning whether all code points were inside of
/// the latin1 space.
fn run_utf16_to_utf16(src: &[u16], mut dst: &mut [u16]) -> Result<bool> {
    let mut all_latin1 = true;
    for ch in core::char::decode_utf16(src.iter().map(|i| u16::from_le(*i))) {
        let ch = ch.map_err(|_| format_err!("invalid utf16 encoding"))?;
        all_latin1 = all_latin1 && u8::try_from(u32::from(ch)).is_ok();
        let result = ch.encode_utf16(dst);
        let size = result.len();
        for item in result {
            *item = item.to_le();
        }
        dst = &mut dst[size..];
    }
    Ok(all_latin1)
}

/// Converts a latin1 string to a latin1 string.
///
/// Given that all byte sequences are valid latin1 strings this is simply a
/// memory copy.
fn latin1_to_latin1(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<()> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u8, u8>(store, instance, (from, src, len), (to, dst, len)) }?;
    log::trace!("latin1-to-latin1 {len}");
    dst.copy_from_slice(src);
    Ok(())
}

/// Converts a latin1 string to a utf16 string.
///
/// This simply inflates the latin1 characters to the u16 code points. The
/// length provided is the same length of the source and destination buffers.
fn latin1_to_utf16(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<()> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u8, u16>(store, instance, (from, src, len), (to, dst, len)) }?;
    for (src, dst) in src.iter().zip(dst) {
        *dst = u16::from(*src).to_le();
    }
    log::trace!("latin1-to-utf16 {len}");
    Ok(())
}

struct CopySizeReturn(usize);

unsafe impl HostResultHasUnwindSentinel for CopySizeReturn {
    type Abi = usize;
    const SENTINEL: usize = usize::MAX;
    fn into_abi(self) -> usize {
        self.0
    }
}

/// Converts utf8 to utf16.
///
/// The length provided is the same unit length of both buffers, and the
/// returned value from this function is how many u16 units were written.
fn utf8_to_utf16(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<CopySizeReturn> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u8, u16>(store, instance, (from, src, len), (to, dst, len)) }?;

    let result = run_utf8_to_utf16(src, dst)?;
    log::trace!("utf8-to-utf16 {len} => {result}");
    Ok(CopySizeReturn(result))
}

fn run_utf8_to_utf16(src: &[u8], dst: &mut [u16]) -> Result<usize> {
    let src = core::str::from_utf8(src).map_err(|_| format_err!("invalid utf8 encoding"))?;
    let mut amt = 0;
    for (i, dst) in src.encode_utf16().zip(dst) {
        *dst = i.to_le();
        amt += 1;
    }
    Ok(amt)
}

struct SizePair {
    src_read: usize,
    dst_written: usize,
}

unsafe impl HostResultHasUnwindSentinel for SizePair {
    type Abi = (usize, usize);
    const SENTINEL: (usize, usize) = (usize::MAX, 0);
    fn into_abi(self) -> (usize, usize) {
        (self.src_read, self.dst_written)
    }
}

/// Converts utf16 to utf8.
///
/// Each buffer is specified independently here and the returned value is a pair
/// of the number of code units read and code units written. This might perform
/// a partial transcode if the destination buffer is not large enough to hold
/// the entire contents.
fn utf16_to_utf8(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    src_len: usize,
    to: u32,
    dst: usize,
    dst_len: usize,
    first_pass: u32,
) -> Result<SizePair> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, mut dst) =
        unsafe { buffers::<u16, u8>(store, instance, (from, src, src_len), (to, dst, dst_len)) }?;

    // This iterator will convert to native endianness and additionally count
    // how many items have been read from the iterator so far. This
    // count is used to return how many of the source code units were read.
    let src_iter_read = Cell::new(0);
    let src_iter = src.iter().map(|i| {
        src_iter_read.set(src_iter_read.get() + 1);
        u16::from_le(*i)
    });

    let mut src_read = 0;
    let mut dst_written = 0;

    for ch in core::char::decode_utf16(src_iter) {
        let ch = ch.map_err(|_| format_err!("invalid utf16 encoding"))?;

        // The spec mandates that the first pass of transcoding bails out on the
        // first multibyte character.
        if first_pass != 0 && u32::from(ch) >= 0x80 {
            break;
        }

        // If the destination doesn't have enough space for this character
        // then the loop is ended and this function will be called later with a
        // larger destination buffer.
        if dst.len() < 4 && dst.len() < ch.len_utf8() {
            break;
        }

        // Record that characters were read and then convert the `char` to
        // utf-8, advancing the destination buffer.
        src_read = src_iter_read.get();
        let len = ch.encode_utf8(dst).len();
        dst_written += len;
        dst = &mut dst[len..];
    }

    log::trace!("utf16-to-utf8 {src_len}/{dst_len} => {src_read}/{dst_written}");
    Ok(SizePair {
        src_read,
        dst_written,
    })
}

/// Converts latin1 to utf8.
///
/// Receives the independent size of both buffers and returns the number of code
/// units read and code units written (both bytes in this case).
///
/// This may perform a partial encoding if the destination is not large enough.
fn latin1_to_utf8(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    src_len: usize,
    to: u32,
    dst: usize,
    dst_len: usize,
    first_pass: u32,
) -> Result<SizePair> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u8, u8>(store, instance, (from, src, src_len), (to, dst, dst_len)) }?;
    // The spec mandates that this transcoding in the first pass halts when a
    // multi-byte utf8 code point is encountered, so handle that here.
    let stop = if first_pass != 0 {
        src.iter().position(|i| *i >= 0x80).unwrap_or(src.len())
    } else {
        src.len()
    };
    let (read, written) = encoding_rs::mem::convert_latin1_to_utf8_partial(&src[..stop], dst);
    log::trace!("latin1-to-utf8 {src_len}/{dst_len} => ({read}, {written})");
    Ok(SizePair {
        src_read: read,
        dst_written: written,
    })
}

/// Converts utf16 to "latin1+utf16", probably using a utf16 encoding.
///
/// The length specified is the length of both the source and destination
/// buffers. If the source string has any characters that don't fit in the
/// latin1 code space (0xff and below) then a utf16-tagged length will be
/// returned. Otherwise the string is "deflated" from a utf16 string to a latin1
/// string and the latin1 length is returned.
fn utf16_to_compact_probably_utf16(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<CopySizeReturn> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u16, u16>(store, instance, (from, src, len), (to, dst, len)) }?;
    let all_latin1 = run_utf16_to_utf16(src, dst)?;
    if all_latin1 {
        let (left, dst, right) = unsafe { dst.align_to_mut::<u8>() };
        assert!(left.is_empty());
        assert!(right.is_empty());
        for i in 0..len {
            dst[i] = dst[2 * i];
        }
        log::trace!("utf16-to-compact-probably-utf16 {len} => latin1 {len}");
        Ok(CopySizeReturn(len))
    } else {
        log::trace!("utf16-to-compact-probably-utf16 {len} => utf16 {len}");
        Ok(CopySizeReturn(len | UTF16_TAG))
    }
}

/// Converts a utf8 string to latin1.
///
/// The length specified is the same length of both the input and the output
/// buffers.
///
/// Returns the number of code units read from the source and the number of code
/// units written to the destination.
///
/// Note that this may not convert the entire source into the destination if the
/// original utf8 string has usvs not representable in latin1.
fn utf8_to_latin1(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<SizePair> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u8, u8>(store, instance, (from, src, len), (to, dst, len)) }?;
    let read = encoding_rs::mem::utf8_latin1_up_to(src);
    let written = encoding_rs::mem::convert_utf8_to_latin1_lossy(&src[..read], dst);
    log::trace!("utf8-to-latin1 {len} => ({read}, {written})");
    Ok(SizePair {
        src_read: read,
        dst_written: written,
    })
}

/// Converts a utf16 string to latin1
///
/// This is the same as `utf8_to_latin1` in terms of parameters/results.
fn utf16_to_latin1(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    len: usize,
    to: u32,
    dst: usize,
) -> Result<SizePair> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u16, u8>(store, instance, (from, src, len), (to, dst, len)) }?;

    let mut size = 0;
    for (src, dst) in src.iter().zip(dst) {
        let src = u16::from_le(*src);
        match u8::try_from(src) {
            Ok(src) => *dst = src,
            Err(_) => break,
        }
        size += 1;
    }
    log::trace!("utf16-to-latin1 {len} => {size}");
    Ok(SizePair {
        src_read: size,
        dst_written: size,
    })
}

/// Converts a utf8 string to a utf16 string which has been partially converted
/// as latin1 prior.
///
/// The original string has already been partially transcoded with
/// `utf8_to_latin1` and that was determined to not be able to transcode the
/// entire string. The substring of the source that couldn't be encoded into
/// latin1 is passed here via `src` and `src_len`.
///
/// The destination buffer is specified by `dst` and `dst_len`. The first
/// `latin1_bytes_so_far` bytes (not code units) of the `dst` buffer have
/// already been filled in with latin1 characters and need to be inflated
/// in-place to their utf16 equivalents.
///
/// After the initial latin1 code units have been inflated the entirety of `src`
/// is then transcoded into the remaining space within `dst`.
fn utf8_to_compact_utf16(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    src_len: usize,
    to: u32,
    dst: usize,
    dst_len: usize,
    latin1_bytes_so_far: usize,
) -> Result<CopySizeReturn> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u8, u16>(store, instance, (from, src, src_len), (to, dst, dst_len)) }?;

    let dst = inflate_latin1_bytes(dst, latin1_bytes_so_far);
    let result = run_utf8_to_utf16(src, dst)?;
    log::trace!("utf8-to-compact-utf16 {src_len}/{dst_len}/{latin1_bytes_so_far} => {result}");
    Ok(CopySizeReturn(result + latin1_bytes_so_far))
}

/// Same as `utf8_to_compact_utf16` but for utf16 source strings.
fn utf16_to_compact_utf16(
    store: &mut dyn VMStore,
    instance: Instance,
    from: u32,
    src: usize,
    src_len: usize,
    to: u32,
    dst: usize,
    dst_len: usize,
    latin1_bytes_so_far: usize,
) -> Result<CopySizeReturn> {
    // SAFETY: integers are valid for every bit pattern.
    let (src, dst) =
        unsafe { buffers::<u16, u16>(store, instance, (from, src, src_len), (to, dst, dst_len)) }?;

    let dst = inflate_latin1_bytes(dst, latin1_bytes_so_far);
    run_utf16_to_utf16(src, dst)?;
    let result = src.len();
    log::trace!("utf16-to-compact-utf16 {src_len}/{dst_len}/{latin1_bytes_so_far} => {result}");
    Ok(CopySizeReturn(result + latin1_bytes_so_far))
}

/// Inflates the `latin1_bytes_so_far` number of bytes written to the beginning
/// of `dst` into u16 codepoints.
///
/// Returns the remaining space in the destination that can be transcoded into,
/// slicing off the prefix of the string that was inflated from the latin1
/// bytes.
fn inflate_latin1_bytes(dst: &mut [u16], latin1_bytes_so_far: usize) -> &mut [u16] {
    // Note that `latin1_bytes_so_far` is a byte measure while `dst` is a region
    // of u16 units. This `split_at_mut` uses the byte index as an index into
    // the u16 unit because each of the latin1 bytes will become a whole code
    // unit in the destination which is 2 bytes large.
    let (to_inflate, rest) = dst.split_at_mut(latin1_bytes_so_far);

    // Use a byte-oriented view to inflate the original latin1 bytes.
    let (left, mid, right) = unsafe { to_inflate.align_to_mut::<u8>() };
    assert!(left.is_empty());
    assert!(right.is_empty());
    for i in (0..latin1_bytes_so_far).rev() {
        mid[2 * i] = mid[i];
        mid[2 * i + 1] = 0;
    }

    return rest;
}

fn resource_new32(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    resource: u32,
    rep: u32,
) -> Result<u32> {
    let resource = TypeResourceTableIndex::from_u32(resource);
    instance.resource_new32(store, resource, rep)
}

fn resource_rep32(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    resource: u32,
    idx: u32,
) -> Result<u32> {
    let resource = TypeResourceTableIndex::from_u32(resource);
    instance.resource_rep32(store, resource, idx)
}

fn resource_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    resource: u32,
    idx: u32,
) -> Result<()> {
    let resource = TypeResourceTableIndex::from_u32(resource);
    instance.resource_drop(store, resource, idx)
}

fn resource_transfer_own(
    store: &mut dyn VMStore,
    instance: Instance,
    src_idx: u32,
    src_table: u32,
    dst_table: u32,
) -> Result<u32> {
    let src_table = TypeResourceTableIndex::from_u32(src_table);
    let dst_table = TypeResourceTableIndex::from_u32(dst_table);
    instance.resource_transfer_own(store, src_idx, src_table, dst_table)
}

fn resource_transfer_borrow(
    store: &mut dyn VMStore,
    instance: Instance,
    src_idx: u32,
    src_table: u32,
    dst_table: u32,
) -> Result<u32> {
    let src_table = TypeResourceTableIndex::from_u32(src_table);
    let dst_table = TypeResourceTableIndex::from_u32(dst_table);
    instance.resource_transfer_borrow(store, src_idx, src_table, dst_table)
}

fn resource_transfer_borrow_to_owner(
    store: &mut dyn VMStore,
    instance: Instance,
    src_table: u32,
    src_idx: u32,
) -> Result<u32> {
    let src_table = TypeResourceTableIndex::from_u32(src_table);
    instance.resource_transfer_borrow_to_owner(store, src_idx, src_table)
}

fn enter_sync_call(
    store: &mut dyn VMStore,
    instance: Instance,
    callee_async: u32,
    callee_instance: u32,
) -> Result<()> {
    store.enter_guest_sync_call(
        callee_async != 0,
        instance.runtime_instance(RuntimeComponentInstanceIndex::from_u32(callee_instance)),
    )
}

fn hostcall_fuel(store: &mut dyn VMStore, _: Instance) -> u64 {
    u64::try_from(store.hostcall_fuel()).unwrap_or(u64::MAX)
}

fn exit_sync_call(store: &mut dyn VMStore, instance: Instance) -> Result<()> {
    store
        .component_resource_tables(Some(instance))?
        .validate_scope_exit()?;
    store.exit_guest_sync_call()
}

#[cfg(feature = "component-model-async")]
fn backpressure_modify(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    increment: u8,
) -> Result<()> {
    store.backpressure_modify(
        instance.runtime_instance(RuntimeComponentInstanceIndex::from_u32(caller_instance)),
        |old| {
            if increment != 0 {
                old.checked_add(1)
            } else {
                old.checked_sub(1)
            }
        },
    )
}

#[cfg(feature = "component-model-async")]
unsafe fn task_return(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    options: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<()> {
    instance.task_return(
        store,
        TypeTupleIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        unsafe { core::slice::from_raw_parts(storage.cast(), storage_len) },
    )
}

#[cfg(feature = "component-model-async")]
fn task_cancel(store: &mut dyn VMStore, instance: Instance, _caller_instance: u32) -> Result<()> {
    instance.task_cancel(store)
}

#[cfg(feature = "component-model-async")]
fn waitable_set_new(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
) -> Result<u32> {
    instance.waitable_set_new(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
    )
}

#[cfg(feature = "component-model-async")]
fn waitable_set_wait(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller: u32,
    options: u32,
    set: u32,
    payload: u32,
) -> Result<u32> {
    instance.waitable_set_wait(store, OptionsIndex::from_u32(options), set, payload)
}

#[cfg(feature = "component-model-async")]
fn waitable_set_poll(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller: u32,
    options: u32,
    set: u32,
    payload: u32,
) -> Result<u32> {
    instance.waitable_set_poll(store, OptionsIndex::from_u32(options), set, payload)
}

#[cfg(feature = "component-model-async")]
fn waitable_set_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    set: u32,
) -> Result<()> {
    instance.waitable_set_drop(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        set,
    )
}

#[cfg(feature = "component-model-async")]
fn waitable_join(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    waitable: u32,
    set: u32,
) -> Result<()> {
    instance.waitable_join(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        waitable,
        set,
    )
}

#[cfg(feature = "component-model-async")]
fn subtask_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    task_id: u32,
) -> Result<()> {
    instance.subtask_drop(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        task_id,
    )
}

#[cfg(feature = "component-model-async")]
fn subtask_cancel(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    async_: u8,
    task_id: u32,
) -> Result<u32> {
    instance.subtask_cancel(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        async_ != 0,
        task_id,
    )
}

#[cfg(feature = "component-model-async")]
unsafe fn prepare_call(
    store: &mut dyn VMStore,
    instance: Instance,
    memory: *mut u8,
    start: *mut u8,
    return_: *mut u8,
    caller_instance: u32,
    callee_instance: u32,
    task_return_type: u32,
    callee_async: u32,
    string_encoding: u32,
    result_count_or_max_if_async: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<()> {
    unsafe {
        store.component_async_store().prepare_call(
            instance,
            memory.cast::<crate::vm::VMMemoryDefinition>(),
            NonNull::new(start).unwrap().cast::<crate::vm::VMFuncRef>(),
            NonNull::new(return_)
                .unwrap()
                .cast::<crate::vm::VMFuncRef>(),
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            RuntimeComponentInstanceIndex::from_u32(callee_instance),
            TypeTupleIndex::from_u32(task_return_type),
            callee_async != 0,
            StringEncoding::from_u8(u8::try_from(string_encoding).unwrap()).unwrap(),
            result_count_or_max_if_async,
            storage.cast::<crate::ValRaw>(),
            storage_len,
        )
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn start_call(
    store: &mut dyn VMStore,
    instance: Instance,
    callback: *mut u8,
    post_return: *mut u8,
    storage: *mut u8,
    storage_len: usize,
    callee: *mut u8,
    param_count: u32,
    result_count: u32,
    flags: u32,
) -> Result<()> {
    unsafe {
        store.component_async_store().start_call(
            instance,
            callback.cast::<crate::vm::VMFuncRef>(),
            post_return.cast::<crate::vm::VMFuncRef>(),
            NonNull::new(callee).unwrap().cast::<crate::vm::VMFuncRef>(),
            param_count,
            result_count,
            flags,
            storage.cast::<core::mem::MaybeUninit<crate::ValRaw>>(),
            storage_len,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn future_transfer(
    store: &mut dyn VMStore,
    instance: Instance,
    src_idx: u32,
    src_table: u32,
    dst_table: u32,
) -> Result<u32> {
    instance.future_transfer(
        store,
        src_idx,
        TypeFutureTableIndex::from_u32(src_table),
        TypeFutureTableIndex::from_u32(dst_table),
    )
}

#[cfg(feature = "component-model-async")]
fn stream_transfer(
    store: &mut dyn VMStore,
    instance: Instance,
    src_idx: u32,
    src_table: u32,
    dst_table: u32,
) -> Result<u32> {
    instance.stream_transfer(
        store,
        src_idx,
        TypeStreamTableIndex::from_u32(src_table),
        TypeStreamTableIndex::from_u32(dst_table),
    )
}

#[cfg(feature = "component-model-async")]
fn error_context_transfer(
    store: &mut dyn VMStore,
    instance: Instance,
    src_idx: u32,
    src_table: u32,
    dst_table: u32,
) -> Result<u32> {
    let src_table = TypeComponentLocalErrorContextTableIndex::from_u32(src_table);
    let dst_table = TypeComponentLocalErrorContextTableIndex::from_u32(dst_table);
    instance.error_context_transfer(store, src_idx, src_table, dst_table)
}

#[cfg(feature = "component-model-async")]
unsafe impl HostResultHasUnwindSentinel for ResourcePair {
    type Abi = u64;
    const SENTINEL: u64 = u64::MAX;

    fn into_abi(self) -> Self::Abi {
        assert!(self.write & (1 << 31) == 0);
        (u64::from(self.write) << 32) | u64::from(self.read)
    }
}

#[cfg(feature = "component-model-async")]
fn future_new(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
) -> Result<ResourcePair> {
    instance.future_new(store, TypeFutureTableIndex::from_u32(ty))
}

#[cfg(feature = "component-model-async")]
fn future_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    future: u32,
    address: u32,
) -> Result<u32> {
    store.component_async_store().future_write(
        instance,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeFutureTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        future,
        address,
    )
}

#[cfg(feature = "component-model-async")]
fn future_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    future: u32,
    address: u32,
) -> Result<u32> {
    store.component_async_store().future_read(
        instance,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeFutureTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        future,
        address,
    )
}

#[cfg(feature = "component-model-async")]
fn future_cancel_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    writer: u32,
) -> Result<u32> {
    instance.future_cancel_write(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeFutureTableIndex::from_u32(ty),
        async_ != 0,
        writer,
    )
}

#[cfg(feature = "component-model-async")]
fn future_cancel_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    reader: u32,
) -> Result<u32> {
    instance.future_cancel_read(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeFutureTableIndex::from_u32(ty),
        async_ != 0,
        reader,
    )
}

#[cfg(feature = "component-model-async")]
fn future_drop_writable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    writer: u32,
) -> Result<()> {
    store.component_async_store().future_drop_writable(
        instance,
        TypeFutureTableIndex::from_u32(ty),
        writer,
    )
}

#[cfg(feature = "component-model-async")]
fn future_drop_readable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    reader: u32,
) -> Result<()> {
    instance.future_drop_readable(store, TypeFutureTableIndex::from_u32(ty), reader)
}

#[cfg(feature = "component-model-async")]
fn stream_new(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
) -> Result<ResourcePair> {
    instance.stream_new(store, TypeStreamTableIndex::from_u32(ty))
}

#[cfg(feature = "component-model-async")]
fn stream_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    stream: u32,
    address: u32,
    count: u32,
) -> Result<u32> {
    store.component_async_store().stream_write(
        instance,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeStreamTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        stream,
        address,
        count,
    )
}

#[cfg(feature = "component-model-async")]
fn stream_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    stream: u32,
    address: u32,
    count: u32,
) -> Result<u32> {
    store.component_async_store().stream_read(
        instance,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeStreamTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        stream,
        address,
        count,
    )
}

#[cfg(feature = "component-model-async")]
fn stream_cancel_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    writer: u32,
) -> Result<u32> {
    instance.stream_cancel_write(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeStreamTableIndex::from_u32(ty),
        async_ != 0,
        writer,
    )
}

#[cfg(feature = "component-model-async")]
fn stream_cancel_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    reader: u32,
) -> Result<u32> {
    instance.stream_cancel_read(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeStreamTableIndex::from_u32(ty),
        async_ != 0,
        reader,
    )
}

#[cfg(feature = "component-model-async")]
fn stream_drop_writable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    writer: u32,
) -> Result<()> {
    store.component_async_store().stream_drop_writable(
        instance,
        TypeStreamTableIndex::from_u32(ty),
        writer,
    )
}

#[cfg(feature = "component-model-async")]
fn stream_drop_readable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    reader: u32,
) -> Result<()> {
    instance.stream_drop_readable(store, TypeStreamTableIndex::from_u32(ty), reader)
}

#[cfg(feature = "component-model-async")]
fn flat_stream_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    payload_size: u32,
    payload_align: u32,
    stream: u32,
    address: u32,
    count: u32,
) -> Result<u32> {
    store.component_async_store().flat_stream_write(
        instance,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeStreamTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        payload_size,
        payload_align,
        stream,
        address,
        count,
    )
}

#[cfg(feature = "component-model-async")]
fn flat_stream_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    payload_size: u32,
    payload_align: u32,
    stream: u32,
    address: u32,
    count: u32,
) -> Result<u32> {
    store.component_async_store().flat_stream_read(
        instance,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        TypeStreamTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        payload_size,
        payload_align,
        stream,
        address,
        count,
    )
}

#[cfg(feature = "component-model-async")]
fn error_context_new(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    options: u32,
    debug_msg_address: u32,
    debug_msg_len: u32,
) -> Result<u32> {
    instance.error_context_new(
        &mut **store,
        TypeComponentLocalErrorContextTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        debug_msg_address,
        debug_msg_len,
    )
}

#[cfg(feature = "component-model-async")]
fn error_context_debug_message(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    options: u32,
    err_ctx_handle: u32,
    debug_msg_address: u32,
) -> Result<()> {
    store.component_async_store().error_context_debug_message(
        instance,
        TypeComponentLocalErrorContextTableIndex::from_u32(ty),
        OptionsIndex::from_u32(options),
        err_ctx_handle,
        debug_msg_address,
    )
}

#[cfg(feature = "component-model-async")]
fn error_context_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    err_ctx_handle: u32,
) -> Result<()> {
    instance.error_context_drop(
        store,
        TypeComponentLocalErrorContextTableIndex::from_u32(ty),
        err_ctx_handle,
    )
}

#[cfg(feature = "component-model-async")]
fn thread_index(store: &mut dyn VMStore, instance: Instance) -> Result<u32> {
    instance.thread_index(store)
}

#[cfg(feature = "component-model-async")]
fn thread_new_indirect(
    store: &mut dyn VMStore,
    instance: Instance,
    caller: u32,
    func_ty_id: u32,
    func_table_idx: u32,
    func_idx: u32,
    context: u32,
) -> Result<u32> {
    store.component_async_store().thread_new_indirect(
        instance,
        RuntimeComponentInstanceIndex::from_u32(caller),
        wasmtime_environ::ModuleInternedTypeIndex::from_u32(func_ty_id),
        RuntimeTableIndex::from_u32(func_table_idx),
        func_idx,
        context as i32,
    )
}

#[cfg(feature = "component-model-async")]
fn thread_resume_later(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    thread_idx: u32,
) -> Result<()> {
    if !instance.resume_thread(
        store,
        RuntimeComponentInstanceIndex::from_u32(caller_instance),
        thread_idx,
        ResumeThread::ResumeLater,
    )? {
        bail_bug!("resumed thread should have been ready");
    }

    Ok(())
}

#[cfg(feature = "component-model-async")]
fn thread_suspend(store: &mut dyn VMStore, instance: Instance, caller: u32) -> Result<bool> {
    instance
        .suspension_intrinsic(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller),
            false,
            SuspensionTarget::None,
        )
        .map(|r| r == WaitResult::Cancelled)
}

#[cfg(feature = "component-model-async")]
fn thread_yield(store: &mut dyn VMStore, instance: Instance, caller_instance: u32) -> Result<bool> {
    instance
        .suspension_intrinsic(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            true,
            SuspensionTarget::None,
        )
        .map(|r| r == WaitResult::Cancelled)
}

#[cfg(feature = "component-model-async")]
fn thread_suspend_then_resume(
    store: &mut dyn VMStore,
    instance: Instance,
    caller: u32,
    thread_idx: u32,
) -> Result<bool> {
    instance
        .suspension_intrinsic(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller),
            false,
            SuspensionTarget::Resume(thread_idx),
        )
        .map(|r| r == WaitResult::Cancelled)
}

#[cfg(feature = "component-model-async")]
fn thread_yield_then_resume(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    thread_idx: u32,
) -> Result<bool> {
    instance
        .suspension_intrinsic(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            true,
            SuspensionTarget::Resume(thread_idx),
        )
        .map(|r| r == WaitResult::Cancelled)
}

#[cfg(feature = "component-model-async")]
fn thread_suspend_then_promote(
    store: &mut dyn VMStore,
    instance: Instance,
    caller: u32,
    thread_idx: u32,
) -> Result<bool> {
    instance
        .suspension_intrinsic(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller),
            false,
            SuspensionTarget::Promote(thread_idx),
        )
        .map(|r| r == WaitResult::Cancelled)
}

#[cfg(feature = "component-model-async")]
fn thread_yield_then_promote(
    store: &mut dyn VMStore,
    instance: Instance,
    caller: u32,
    thread_idx: u32,
) -> Result<bool> {
    instance
        .suspension_intrinsic(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller),
            true,
            SuspensionTarget::Promote(thread_idx),
        )
        .map(|r| r == WaitResult::Cancelled)
}

#[cfg(feature = "gc")]
fn retry_gc_libcall<T: Send>(
    store: &mut dyn VMStore,
    f: impl Fn(&mut crate::store::StoreOpaque) -> Result<T> + Send + Sync,
) -> Result<T> {
    use crate::runtime::vm;
    use crate::store::Asyncness;

    let (mut limiter, store) = store.resource_limiter_and_store_opaque();
    if store.can_block() {
        #[cfg(feature = "async")]
        {
            store.with_blocking(|store, cx| {
                cx.block_on(store.retry_after_gc_async(
                    limiter.as_mut(),
                    (),
                    Asyncness::Yes,
                    |store, ()| f(store),
                ))
            })?
        }
        #[cfg(not(feature = "async"))]
        unreachable!()
    } else {
        vm::one_poll(store.retry_after_gc_async(
            limiter.as_mut(),
            (),
            Asyncness::No,
            |store, ()| f(store),
        ))
        .ok_or_else(|| format_err!("GC libcall unexpectedly blocked in sync context"))?
    }
}

#[cfg(feature = "gc")]
pub(crate) mod gc_strings {
    use super::*;
    use crate::StorageType;
    use crate::runtime::vm::VMGcRef;

    pub(crate) const MAX_STRING_BYTE_LENGTH: usize = (1 << 31) - 1;

    pub(crate) enum GcStringBytes<'a> {
        Utf8(&'a str),
        Latin1(&'a [u8]),
        Utf16(&'a [u8]),
    }

    pub(super) fn decode_string_encoding(val: u32) -> Result<StringEncoding> {
        u8::try_from(val)
            .ok()
            .and_then(StringEncoding::from_u8)
            .ok_or_else(|| format_err!("invalid component string encoding {val}"))
    }

    pub(super) fn decode_fixed_encoding(val: u32) -> Result<FixedEncoding> {
        match val {
            0 => Ok(FixedEncoding::Utf8),
            1 => Ok(FixedEncoding::Utf16),
            2 => Ok(FixedEncoding::Latin1),
            _ => bail!("invalid fixed string encoding {val}"),
        }
    }

    pub(crate) fn decode_and_validate_bytes(
        encoding: FixedEncoding,
        bytes: &[u8],
    ) -> Result<GcStringBytes<'_>> {
        match encoding {
            FixedEncoding::Utf8 => {
                let s = core::str::from_utf8(bytes)
                    .map_err(|_| format_err!("invalid utf8 encoding"))?;
                Ok(GcStringBytes::Utf8(s))
            }
            FixedEncoding::Latin1 => Ok(GcStringBytes::Latin1(bytes)),
            FixedEncoding::Utf16 => {
                ensure!(bytes.len() % 2 == 0, "invalid utf16 byte length");
                for ch in core::char::decode_utf16(
                    bytes
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]])),
                ) {
                    if ch.is_err() {
                        bail!("invalid utf16 encoding");
                    }
                }
                Ok(GcStringBytes::Utf16(bytes))
            }
        }
    }

    pub(crate) fn validate_gc_string_byte_len(len: u32, elem_size: u32) -> Result<u32> {
        let total_bytes = len
            .checked_mul(elem_size)
            .ok_or_else(|| format_err!("GC string byte length overflow"))?;
        let total_bytes_usize = usize::try_from(total_bytes)
            .map_err(|_| format_err!("GC string byte length overflow"))?;
        ensure!(
            total_bytes_usize <= MAX_STRING_BYTE_LENGTH,
            "string byte length {total_bytes} exceeds maximum"
        );
        Ok(total_bytes)
    }

    pub(crate) fn validate_gc_string_header(
        store_opaque: &mut crate::store::StoreOpaque,
        gc_ref: &VMGcRef,
        encoding: StringEncoding,
    ) -> Result<(FixedEncoding, u32, u32)> {
        ensure!(!gc_ref.is_i31(), "expected GC array string reference");
        let ty = {
            let gc_store = store_opaque.require_gc_store()?;
            if gc_ref
                .as_arrayref(&**gc_store.gc_heap.get())
                .is_none()
            {
                bail!("expected GC array string reference");
            }
            gc_store.header(gc_ref)?.ty
        };

        let (fe, (expected_ty, layout)) = match encoding {
            StringEncoding::Utf8 => (
                FixedEncoding::Utf8,
                store_opaque.gc_string_array_pre(StorageType::I8)?,
            ),
            StringEncoding::Utf16 => (
                FixedEncoding::Utf16,
                store_opaque.gc_string_array_pre(StorageType::I16)?,
            ),
            StringEncoding::CompactUtf16 => {
                let (i8_ty, i8_layout) = store_opaque.gc_string_array_pre(StorageType::I8)?;
                if ty == i8_ty {
                    (FixedEncoding::Latin1, (i8_ty, i8_layout))
                } else {
                    (
                        FixedEncoding::Utf16,
                        store_opaque.gc_string_array_pre(StorageType::I16)?,
                    )
                }
            }
        };
        if ty != expected_ty {
            if let Some(sub_ty) = store_opaque.engine().signatures().borrow(ty) {
                if let wasmtime_environ::WasmCompositeInnerType::Array(arr) =
                    &sub_ty.composite_type.inner
                {
                    if sub_ty.is_final
                        && sub_ty.supertype.is_none()
                        && !sub_ty.composite_type.shared
                        && !arr.0.mutable
                    {
                        bail!("string GC array type incompatible with encoding {encoding:?}");
                    }
                }
            }
            bail!("expected final immutable singleton-rec-group GC array for string");
        }

        let gc_store = store_opaque.require_gc_store()?;
        let arr = gc_ref
            .as_arrayref(&**gc_store.gc_heap.get())
            .ok_or_else(|| format_err!("expected GC array string reference"))?
            .unchecked_copy();
        let len = gc_store.array_len(&arr)?;
        let total_bytes = validate_gc_string_byte_len(len, layout.elem_size)?;
        Ok((fe, layout.base_size, total_bytes))
    }

    pub(crate) fn read_gc_string_bytes<'a>(
        store_opaque: &'a mut crate::store::StoreOpaque,
        gc_ref: &VMGcRef,
        encoding: StringEncoding,
    ) -> Result<(FixedEncoding, &'a [u8])> {
        let (fe, base_size, total_bytes) =
            validate_gc_string_header(store_opaque, gc_ref, encoding)?;
        let gc_store = store_opaque.require_gc_store()?;
        let bytes = gc_store
            .gc_object_data(gc_ref)?
            .slice(base_size, total_bytes)?;
        Ok((fe, bytes))
    }

    pub(super) fn plan_transcode(
        src: &GcStringBytes<'_>,
        dst_encoding: StringEncoding,
    ) -> Result<(FixedEncoding, usize)> {
        let (dst_fe, byte_len) = match (src, dst_encoding) {
            (GcStringBytes::Utf8(s), StringEncoding::Utf8) => (FixedEncoding::Utf8, s.len()),
            (GcStringBytes::Utf8(s), StringEncoding::Utf16) => (
                FixedEncoding::Utf16,
                s.encode_utf16()
                    .count()
                    .checked_mul(2)
                    .ok_or_else(|| format_err!("GC string byte length overflow"))?,
            ),
            (GcStringBytes::Utf8(s), StringEncoding::CompactUtf16) => {
                let mut char_count = 0usize;
                let mut utf16_units = 0usize;
                let mut all_latin1 = true;
                for ch in s.chars() {
                    char_count += 1;
                    utf16_units += ch.len_utf16();
                    if u32::from(ch) > 0xff {
                        all_latin1 = false;
                    }
                }
                if all_latin1 {
                    (FixedEncoding::Latin1, char_count)
                } else {
                    (
                        FixedEncoding::Utf16,
                        utf16_units
                            .checked_mul(2)
                            .ok_or_else(|| format_err!("GC string byte length overflow"))?,
                    )
                }
            }
            (GcStringBytes::Latin1(b), StringEncoding::Utf8) => {
                let len = b.iter().map(|&byte| if byte < 0x80 { 1 } else { 2 }).sum();
                (FixedEncoding::Utf8, len)
            }
            (GcStringBytes::Latin1(b), StringEncoding::Utf16) => (
                FixedEncoding::Utf16,
                b.len()
                    .checked_mul(2)
                    .ok_or_else(|| format_err!("GC string byte length overflow"))?,
            ),
            (GcStringBytes::Latin1(b), StringEncoding::CompactUtf16) => {
                (FixedEncoding::Latin1, b.len())
            }
            (GcStringBytes::Utf16(b), StringEncoding::Utf8) => {
                let mut len = 0usize;
                for ch in core::char::decode_utf16(
                    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])),
                ) {
                    len += ch.map_err(|_| format_err!("invalid utf16 encoding"))?.len_utf8();
                }
                (FixedEncoding::Utf8, len)
            }
            (GcStringBytes::Utf16(b), StringEncoding::Utf16) => (FixedEncoding::Utf16, b.len()),
            (GcStringBytes::Utf16(b), StringEncoding::CompactUtf16) => {
                let all_latin1 = b
                    .chunks_exact(2)
                    .all(|c| u16::from_le_bytes([c[0], c[1]]) <= 0xff);
                if all_latin1 {
                    (FixedEncoding::Latin1, b.len() / 2)
                } else {
                    (FixedEncoding::Utf16, b.len())
                }
            }
        };
        ensure!(
            byte_len <= MAX_STRING_BYTE_LENGTH,
            "string length {byte_len} exceeds maximum"
        );
        Ok((dst_fe, byte_len))
    }

    pub(super) fn write_transcoded_bytes(
        src: &GcStringBytes<'_>,
        dst_fe: FixedEncoding,
        dst: &mut [u8],
    ) {
        match (src, dst_fe) {
            (GcStringBytes::Utf8(s), FixedEncoding::Utf8) => dst.copy_from_slice(s.as_bytes()),
            (GcStringBytes::Utf8(s), FixedEncoding::Latin1) => {
                for (d, ch) in dst.iter_mut().zip(s.chars()) {
                    *d = u8::try_from(u32::from(ch)).unwrap();
                }
            }
            (GcStringBytes::Utf8(s), FixedEncoding::Utf16) => {
                for (chunk, unit) in dst.chunks_exact_mut(2).zip(s.encode_utf16()) {
                    chunk.copy_from_slice(&unit.to_le_bytes());
                }
            }
            (GcStringBytes::Latin1(b), FixedEncoding::Latin1) => dst.copy_from_slice(b),
            (GcStringBytes::Latin1(b), FixedEncoding::Utf8) => {
                let mut pos = 0;
                for &byte in *b {
                    if byte < 0x80 {
                        dst[pos] = byte;
                        pos += 1;
                    } else {
                        dst[pos] = (byte >> 6) | 0xc0;
                        dst[pos + 1] = (byte & 0x3f) | 0x80;
                        pos += 2;
                    }
                }
            }
            (GcStringBytes::Latin1(b), FixedEncoding::Utf16) => {
                for (chunk, &byte) in dst.chunks_exact_mut(2).zip(*b) {
                    chunk.copy_from_slice(&[byte, 0]);
                }
            }
            (GcStringBytes::Utf16(b), FixedEncoding::Utf16) => dst.copy_from_slice(b),
            (GcStringBytes::Utf16(b), FixedEncoding::Latin1) => {
                for (d, chunk) in dst.iter_mut().zip(b.chunks_exact(2)) {
                    *d = chunk[0];
                }
            }
            (GcStringBytes::Utf16(b), FixedEncoding::Utf8) => {
                let mut pos = 0;
                for ch in core::char::decode_utf16(
                    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])),
                ) {
                    let ch = ch.unwrap();
                    pos += ch.encode_utf8(&mut dst[pos..]).len();
                }
            }
        }
    }

    pub(super) fn alloc_gc_string_bytes(
        store: &mut dyn VMStore,
        dst_fe: FixedEncoding,
        bytes: &[u8],
    ) -> Result<u32> {
        let arr_len = u32::try_from(match dst_fe {
            FixedEncoding::Utf8 | FixedEncoding::Latin1 => bytes.len(),
            FixedEncoding::Utf16 => bytes.len() / 2,
        })?;
        let storage = match dst_fe {
            FixedEncoding::Utf8 | FixedEncoding::Latin1 => StorageType::I8,
            FixedEncoding::Utf16 => StorageType::I16,
        };

        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let (dst_shared_ty, layout) = store_opaque.gc_string_array_pre(storage)?;

        retry_gc_libcall(store, |store| {
            let gc_store = store.unwrap_gc_store_mut();
            let dst_arr = match gc_store.alloc_uninit_array(dst_shared_ty, arr_len, &layout)? {
                Ok(arr) => arr,
                Err(bytes_needed) => {
                    return Err(crate::GcHeapOutOfMemory::new((), bytes_needed).into());
                }
            };
            if !bytes.is_empty() {
                if let Err(e) = gc_store
                    .gc_object_data_mut(dst_arr.as_gc_ref())
                    .and_then(|d| d.copy_from_slice(layout.base_size, bytes))
                {
                    let _ = gc_store.dealloc_uninit_array(dst_arr);
                    return Err(e);
                }
            }
            let exposed = gc_store.expose_gc_ref_to_wasm(dst_arr.into())?;
            Ok(exposed.get())
        })
    }

    // Keep the temporary independent of the store so that neither a GC
    // allocation nor a guest-memory write overlaps the source borrow.
    pub(super) fn string_buffer<'a>(
        stack: &'a mut [u8; 4096],
        heap: &'a mut Vec<u8>,
        len: usize,
    ) -> Result<&'a mut [u8]> {
        if len <= stack.len() {
            return Ok(&mut stack[..len]);
        }
        heap.try_reserve_exact(len)
            .map_err(|_| format_err!("out of memory allocating transcoded GC string buffer"))?;
        heap.resize(len, 0);
        Ok(heap)
    }
}

fn gc_array_copy(
    store: &mut dyn VMStore,
    instance: Instance,
    dst_ty: u32,
    scratch_raw: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, dst_ty, scratch_raw);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        use crate::runtime::vm::VMGcRef;
        use wasmtime_environ::{GcLayout, ModuleInternedTypeIndex};

        let dst_shared_ty = instance
            .id()
            .get(store)
            .component()
            .signatures()
            .shared_type(ModuleInternedTypeIndex::from_bits(dst_ty))
            .ok_or_else(|| format_err!("missing shared type for gc array {dst_ty}"))?;
        let array_layout = match store.engine().signatures().layout(dst_shared_ty) {
            Some(GcLayout::Array(layout)) => layout,
            _ => bail!("expected GC array layout for {dst_shared_ty:?}"),
        };
        let Some(raw_src) = VMGcRef::from_raw_u32(scratch_raw) else {
            return Err(crate::Trap::NullReference.into());
        };

        let src_cloned = store.require_gc_store_mut()?.clone_gc_ref(&raw_src);
        let scope = store.gc_roots().enter_lifo_scope();
        let store_id = store.id();
        let src_root = match store.gc_roots_mut().push_lifo_root(store_id, src_cloned) {
            Ok(root) => root,
            Err((gc_ref, oom)) => {
                store.unwrap_gc_store_mut().drop_gc_ref(gc_ref);
                store.exit_gc_lifo_scope(scope);
                return Err(oom.into());
            }
        };

        let result = retry_gc_libcall(store, |store| {
            let src_gc_ref = src_root.get_gc_ref(store).unwrap().unchecked_copy();
            let gc_store = store.unwrap_gc_store_mut();
            let Some(src_arr) = src_gc_ref
                .as_arrayref(&**gc_store.gc_heap.get())
                .map(|a| a.unchecked_copy())
            else {
                bail!("expected GC array reference in `gc_array_copy`");
            };
            let len = gc_store.array_len(&src_arr)?;
            let dst_arr = match gc_store.alloc_uninit_array(dst_shared_ty, len, &array_layout)? {
                Ok(arr) => arr,
                Err(bytes_needed) => {
                    return Err(crate::GcHeapOutOfMemory::new((), bytes_needed).into());
                }
            };
            if !array_layout.elems_are_gc_refs {
                let total_bytes = u32::try_from(
                    u64::from(len)
                        .checked_mul(u64::from(array_layout.elem_size))
                        .ok_or_else(|| format_err!("GC array byte length overflow"))?,
                )?;
                if total_bytes > 0 {
                    if let Err(e) = gc_store.copy_object_bytes(
                        &src_gc_ref,
                        array_layout.base_size,
                        dst_arr.as_gc_ref(),
                        array_layout.base_size,
                        total_bytes,
                    ) {
                        let _ = gc_store.dealloc_uninit_array(dst_arr);
                        return Err(e);
                    }
                }
            } else {
                let copy_refs_res: Result<()> = (|| {
                    for i in 0..len {
                        let offset = array_layout
                            .elem_offset(i)
                            .ok_or_else(|| format_err!("GC array element offset overflow"))?;
                        let raw = gc_store.gc_object_data(&src_gc_ref)?.read_u32(offset)?;
                        let cloned_raw = match VMGcRef::from_raw_u32(raw) {
                            Some(elem_ref) => gc_store.clone_gc_ref(&elem_ref).as_raw_u32(),
                            None => 0,
                        };
                        gc_store
                            .gc_object_data_mut(dst_arr.as_gc_ref())?
                            .write_u32(offset, cloned_raw)?;
                    }
                    Ok(())
                })();
                if let Err(e) = copy_refs_res {
                    let _ = gc_store.dealloc_uninit_array(dst_arr);
                    return Err(e);
                }
            }
            let exposed = gc_store.expose_gc_ref_to_wasm(dst_arr.into())?;
            Ok(exposed.get())
        });

        store.exit_gc_lifo_scope(scope);
        result
    }
}

fn gc_string_from_gc(
    store: &mut dyn VMStore,
    _instance: Instance,
    src_encoding: u32,
    dst_encoding: u32,
    src_raw: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, src_encoding, dst_encoding, src_raw);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        use crate::runtime::vm::VMGcRef;

        let src_enc = gc_strings::decode_string_encoding(src_encoding)?;
        let dst_enc = gc_strings::decode_string_encoding(dst_encoding)?;
        let Some(raw_src) = VMGcRef::from_raw_u32(src_raw) else {
            return Err(crate::Trap::NullReference.into());
        };
        let mut stack_buf = [0u8; 4096];
        let mut heap_buf = Vec::new();
        let (dst_fe, dst_byte_len) = {
            let (_, store_opaque) = store.resource_limiter_and_store_opaque();
            let (src_fe, bytes) =
                gc_strings::read_gc_string_bytes(store_opaque, &raw_src, src_enc)?;
            let src = gc_strings::decode_and_validate_bytes(src_fe, bytes)?;
            let (dst_fe, dst_byte_len) = gc_strings::plan_transcode(&src, dst_enc)?;
            let out: &mut [u8] = if dst_byte_len <= stack_buf.len() {
                &mut stack_buf[..dst_byte_len]
            } else {
                heap_buf.try_reserve_exact(dst_byte_len).map_err(|_| {
                    format_err!("out of memory allocating transcoded GC string buffer")
                })?;
                heap_buf.resize(dst_byte_len, 0);
                &mut heap_buf
            };
            gc_strings::write_transcoded_bytes(&src, dst_fe, out);
            (dst_fe, dst_byte_len)
        };
        let bytes = if dst_byte_len <= stack_buf.len() {
            &stack_buf[..dst_byte_len]
        } else {
            &heap_buf[..dst_byte_len]
        };
        gc_strings::alloc_gc_string_bytes(store, dst_fe, bytes)
    }
}

fn gc_string_from_linear(
    store: &mut dyn VMStore,
    instance: Instance,
    src_encoding: u32,
    dst_encoding: u32,
    memory: u32,
    src: usize,
    src_len: usize,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, memory, src_encoding, dst_encoding, src, src_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let src_fe = gc_strings::decode_fixed_encoding(src_encoding)?;
        let dst_enc = gc_strings::decode_string_encoding(dst_encoding)?;
        let src_byte_len = src_len
            .checked_mul(usize::from(src_fe.width()))
            .ok_or_else(|| format_err!("string byte length overflow"))?;
        ensure!(
            src_byte_len <= gc_strings::MAX_STRING_BYTE_LENGTH,
            "string byte length overflow"
        );
        let raw_bytes = if src_byte_len == 0 {
            &[]
        } else {
            let Some(mem) = instance
                .id()
                .get(store)
                .runtime_memory_handle(RuntimeMemoryIndex::from_u32(memory))
            else {
                bail_bug!("uninitialized GC string source memory");
            };
            let Some(bytes) = mem
                .data_in_store(store)
                .get(src..)
                .and_then(|b| b.get(..src_byte_len))
            else {
                bail_bug!("out-of-bounds GC string source");
            };
            bytes
        };
        let src_bytes = gc_strings::decode_and_validate_bytes(src_fe, raw_bytes)?;
        let (dst_fe, dst_byte_len) = gc_strings::plan_transcode(&src_bytes, dst_enc)?;
        let mut stack = [0; 4096];
        let mut heap = Vec::new();
        let bytes = gc_strings::string_buffer(&mut stack, &mut heap, dst_byte_len)?;
        gc_strings::write_transcoded_bytes(&src_bytes, dst_fe, bytes);
        gc_strings::alloc_gc_string_bytes(store, dst_fe, bytes)
    }
}

fn gc_string_prepare_to_linear(
    store: &mut dyn VMStore,
    _instance: Instance,
    src_encoding: u32,
    dst_encoding: u32,
    src_raw: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, src_encoding, dst_encoding, src_raw);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        use crate::runtime::vm::VMGcRef;

        let src_enc = gc_strings::decode_string_encoding(src_encoding)?;
        let dst_enc = gc_strings::decode_string_encoding(dst_encoding)?;
        let Some(raw_src) = VMGcRef::from_raw_u32(src_raw) else {
            return Err(crate::Trap::NullReference.into());
        };
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let (src_fe, bytes) =
            gc_strings::read_gc_string_bytes(store_opaque, &raw_src, src_enc)?;
        let src = gc_strings::decode_and_validate_bytes(src_fe, bytes)?;
        let (dst_fe, dst_byte_len) = gc_strings::plan_transcode(&src, dst_enc)?;
        let len_u32 = u32::try_from(dst_byte_len)?;
        let is_utf16_tag = matches!(
            (dst_enc, dst_fe),
            (StringEncoding::CompactUtf16, FixedEncoding::Utf16)
        );
        Ok(len_u32 | if is_utf16_tag { 1u32 << 31 } else { 0 })
    }
}

fn gc_string_write_to_linear(
    store: &mut dyn VMStore,
    instance: Instance,
    src_encoding: u32,
    dst_encoding: u32,
    src_raw: u32,
    memory: u32,
    dst: usize,
    dst_byte_len: usize,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (
            store,
            instance,
            memory,
            src_encoding,
            dst_encoding,
            src_raw,
            dst,
            dst_byte_len,
        );
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        use crate::runtime::vm::VMGcRef;

        let src_enc = gc_strings::decode_string_encoding(src_encoding)?;
        let dst_enc = gc_strings::decode_string_encoding(dst_encoding)?;
        let Some(raw_src) = VMGcRef::from_raw_u32(src_raw) else {
            return Err(crate::Trap::NullReference.into());
        };
        if dst_byte_len == 0 {
            return Ok(());
        }
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let (src_fe, bytes) =
            gc_strings::read_gc_string_bytes(store_opaque, &raw_src, src_enc)?;
        let src = gc_strings::decode_and_validate_bytes(src_fe, bytes)?;
        let (dst_fe, expected_len) = gc_strings::plan_transcode(&src, dst_enc)?;
        ensure!(dst_byte_len == expected_len, "mismatched string byte length");
        let mut stack = [0; 4096];
        let mut heap = Vec::new();
        let bytes = gc_strings::string_buffer(&mut stack, &mut heap, dst_byte_len)?;
        gc_strings::write_transcoded_bytes(&src, dst_fe, bytes);
        let Some(mem) = instance
            .id()
            .get(store)
            .runtime_memory_handle(RuntimeMemoryIndex::from_u32(memory))
        else {
            bail_bug!("uninitialized GC string destination memory");
        };
        let Some(end) = dst.checked_add(dst_byte_len) else {
            bail_bug!("overflowing GC string destination");
        };
        let Ok(out) = mem.internal_data_range_mut(store, dst..end) else {
            bail_bug!("out-of-bounds GC string destination");
        };
        out.copy_from_slice(bytes);
        Ok(())
    }
}

#[cfg(feature = "gc")]
pub(crate) mod gc_handles {
    use super::*;
    use crate::runtime::vm::VMGcRef;
    use crate::runtime::vm::component::ComponentHandleRef;
    use core::any::Any;

    fn alloc_handle_ref_rooted(
        store: &mut dyn VMStore,
        handle_ref: ComponentHandleRef,
    ) -> Result<crate::OwnedRooted<crate::ExternRef>> {
        retry_gc_libcall(store, move |store| {
            let value: Box<dyn Any + Send + Sync> = Box::new(handle_ref);
            let ext = {
                let gc_store = store.require_gc_store_mut()?;
                match gc_store.alloc_externref(value)? {
                    Ok(ext) => ext,
                    Err((_value, bytes_needed)) => {
                        return Err(crate::GcHeapOutOfMemory::new((), bytes_needed).into());
                    }
                }
            };
            let mut no_gc = crate::store::AutoAssertNoGc::new(store);
            Ok(crate::OwnedRooted::new(&mut no_gc, ext.into())?)
        })
    }

    fn get_or_alloc_handle_ref_rooted(
        store: &mut dyn VMStore,
        instance: Instance,
        runtime_instance: RuntimeComponentInstanceIndex,
        ty: Option<TypeResourceTableIndex>,
        index: u32,
    ) -> Result<crate::OwnedRooted<crate::ExternRef>> {
        let generation = {
            let (_, store_opaque) = store.resource_limiter_and_store_opaque();
            if let Some(existing) =
                instance.get_cached_handle_ref(store_opaque, runtime_instance, index)?
            {
                return Ok(existing);
            }
            if let Some(ty) = ty {
                instance.resource_handle_generation(store_opaque, ty, index)?
            } else {
                instance.handle_table_generation(store_opaque, runtime_instance, index)?
            }
        };
        let store_id = store.id();
        let owned = alloc_handle_ref_rooted(
            store,
            ComponentHandleRef {
                store_id,
                instance_id: Some(instance.id()),
                runtime_instance: if ty.is_some() {
                    None
                } else {
                    Some(runtime_instance)
                },
                ty,
                index,
                generation,
            },
        )?;
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        instance.set_cached_handle_ref(
            store_opaque,
            runtime_instance,
            index,
            generation,
            owned.clone(),
        )?;
        Ok(owned)
    }

    fn expose_owned_externref(
        store: &mut dyn VMStore,
        owned: &crate::OwnedRooted<crate::ExternRef>,
    ) -> Result<u32> {
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let mut no_gc = crate::store::AutoAssertNoGc::new(store_opaque);
        owned._to_raw(&mut no_gc)
    }

    fn read_handle_ref(store: &mut crate::store::StoreOpaque, raw: u32) -> Result<ComponentHandleRef> {
        let Some(gc_ref) = VMGcRef::from_raw_u32(raw) else {
            return Err(crate::Trap::NullReference.into());
        };
        ensure!(!gc_ref.is_i31(), "expected externref handle");
        let gc_store = store.require_gc_store()?;
        let Some(ext) = gc_ref.as_externref(&**gc_store.gc_heap.get()) else {
            bail!("expected externref handle");
        };
        let host_data = gc_store.externref_host_data(ext)?;
        host_data
            .downcast_ref::<ComponentHandleRef>()
            .copied()
            .ok_or_else(|| format_err!("externref is not a component handle"))
    }

    pub(super) fn box_handle_ref(
        store: &mut dyn VMStore,
        instance: Instance,
        ty: TypeResourceTableIndex,
        index: u32,
    ) -> Result<u32> {
        let runtime_instance = {
            let (_, store_opaque) = store.resource_limiter_and_store_opaque();
            instance.resource_handle_table_instance(store_opaque, ty)
        };
        let owned = get_or_alloc_handle_ref_rooted(
            store,
            instance,
            runtime_instance,
            Some(ty),
            index,
        )?;
        expose_owned_externref(store, &owned)
    }

    pub(super) fn unbox_handle_ref(
        store: &mut dyn VMStore,
        instance: Instance,
        ty: TypeResourceTableIndex,
        raw: u32,
    ) -> Result<u32> {
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let handle_ref = read_handle_ref(store_opaque, raw)?;
        ensure!(
            handle_ref.store_id == store_opaque.id(),
            "resource handle belongs to a different store"
        );
        ensure!(
            handle_ref.instance_id == Some(instance.id()),
            "resource handle belongs to a different component instance"
        );
        ensure!(
            handle_ref.ty == Some(ty),
            "resource handle belongs to a different resource type"
        );
        let live_gen = instance.resource_handle_generation(store_opaque, ty, handle_ref.index)?;
        ensure!(
            live_gen == handle_ref.generation,
            "stale or dropped resource handle"
        );
        Ok(handle_ref.index)
    }

    #[cfg(feature = "component-model-async")]
    pub(crate) fn box_async_handle_ref(
        store: &mut dyn VMStore,
        instance: Instance,
        runtime_instance: RuntimeComponentInstanceIndex,
        index: u32,
    ) -> Result<u32> {
        let owned = get_or_alloc_handle_ref_rooted(store, instance, runtime_instance, None, index)?;
        expose_owned_externref(store, &owned)
    }

    #[cfg(feature = "component-model-async")]
    pub(super) fn box_async_handle_ref_pair(
        store: &mut dyn VMStore,
        instance: Instance,
        runtime_instance: RuntimeComponentInstanceIndex,
        pair: &ResourcePair,
    ) -> Result<(u32, u32)> {
        let read_owned =
            get_or_alloc_handle_ref_rooted(store, instance, runtime_instance, None, pair.read)?;
        let write_owned =
            get_or_alloc_handle_ref_rooted(store, instance, runtime_instance, None, pair.write)?;
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let mut no_gc = crate::store::AutoAssertNoGc::new(store_opaque);
        let read_raw = read_owned._to_raw(&mut no_gc)?;
        let write_raw = write_owned._to_raw(&mut no_gc)?;
        Ok((read_raw, write_raw))
    }

    pub(super) fn box_new_handle_ref(
        store: &mut dyn VMStore,
        instance: Instance,
        runtime_instance: RuntimeComponentInstanceIndex,
        index: u32,
    ) -> Result<u32> {
        let (generation, resource_ty) = {
            let (_, store_opaque) = store.resource_limiter_and_store_opaque();
            if instance
                .get_cached_handle_ref(store_opaque, runtime_instance, index)?
                .is_some()
            {
                bail!("handle {index} already has a handle-ref");
            }
            let generation =
                instance.handle_table_generation(store_opaque, runtime_instance, index)?;
            let resource_ty =
                instance.handle_slot_resource_ty(store_opaque, runtime_instance, index)?;
            (generation, resource_ty)
        };
        let store_id = store.id();
        let owned = alloc_handle_ref_rooted(
            store,
            ComponentHandleRef {
                store_id,
                instance_id: Some(instance.id()),
                runtime_instance: if resource_ty.is_some() {
                    None
                } else {
                    Some(runtime_instance)
                },
                ty: resource_ty,
                index,
                generation,
            },
        )?;
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        instance.set_cached_handle_ref(
            store_opaque,
            runtime_instance,
            index,
            generation,
            owned.clone(),
        )?;
        expose_owned_externref(store, &owned)
    }

    pub(super) fn get_handle_ref_in_bounds(
        store: &mut dyn VMStore,
        instance: Instance,
        runtime_instance: RuntimeComponentInstanceIndex,
        index: u32,
    ) -> Result<u32> {
        let owned = {
            let (_, store_opaque) = store.resource_limiter_and_store_opaque();
            instance.get_handle_ref_in_bounds(store_opaque, runtime_instance, index)?
        };
        match owned {
            Some(owned) => expose_owned_externref(store, &owned),
            None => Ok(0),
        }
    }

    #[cfg(feature = "component-model-async")]
    pub(crate) fn unbox_async_handle_ref(
        store: &mut dyn VMStore,
        instance: Instance,
        runtime_instance: RuntimeComponentInstanceIndex,
        raw: u32,
    ) -> Result<u32> {
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let handle_ref = read_handle_ref(store_opaque, raw)?;
        ensure!(
            handle_ref.store_id == store_opaque.id(),
            "handle belongs to a different store"
        );
        ensure!(
            handle_ref.instance_id == Some(instance.id()),
            "handle belongs to a different component instance"
        );
        ensure!(
            handle_ref.ty.is_none(),
            "resource handle cannot be used as an async handle"
        );
        ensure!(
            handle_ref.runtime_instance == Some(runtime_instance),
            "handle belongs to a different component sub-instance"
        );
        let live_gen =
            instance.handle_table_generation(store_opaque, runtime_instance, handle_ref.index)?;
        ensure!(
            live_gen == handle_ref.generation,
            "stale or dropped handle"
        );
        Ok(handle_ref.index)
    }

    pub(super) fn unbox_any_handle_ref(
        store: &mut dyn VMStore,
        instance: Instance,
        runtime_instance: RuntimeComponentInstanceIndex,
        raw: u32,
    ) -> Result<u32> {
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        let handle_ref = read_handle_ref(store_opaque, raw)?;
        ensure!(
            handle_ref.store_id == store_opaque.id(),
            "handle belongs to a different store"
        );
        ensure!(
            handle_ref.instance_id == Some(instance.id()),
            "handle belongs to a different component instance"
        );
        let live_gen = if let Some(ty) = handle_ref.ty {
            instance.resource_handle_generation(store_opaque, ty, handle_ref.index)?
        } else {
            ensure!(
                handle_ref.runtime_instance == Some(runtime_instance),
                "handle belongs to a different component sub-instance"
            );
            instance.handle_table_generation(store_opaque, runtime_instance, handle_ref.index)?
        };
        ensure!(
            live_gen == handle_ref.generation,
            "stale or dropped handle"
        );
        Ok(handle_ref.index)
    }
}

fn gc_resource_new(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    resource: u32,
    rep: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, resource, rep);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let ty = TypeResourceTableIndex::from_u32(resource);
        let idx = {
            let (_, store_opaque) = store.resource_limiter_and_store_opaque();
            instance.resource_new32(store_opaque, ty, rep)?
        };
        match gc_handles::box_handle_ref(store, instance, ty, idx) {
            Ok(raw) => Ok(raw),
            Err(e) => {
                if let Ok(mut tables) = store.component_resource_tables(Some(instance)) {
                    let _ = tables.resource_drop(TypedResourceIndex::Component { ty, index: idx });
                }
                Err(e)
            }
        }
    }
}

fn gc_resource_rep(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    resource: u32,
    handle: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, resource, handle);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let ty = TypeResourceTableIndex::from_u32(resource);
        let idx = gc_handles::unbox_handle_ref(store, instance, ty, handle)?;
        let (_, store_opaque) = store.resource_limiter_and_store_opaque();
        instance.resource_rep32(store_opaque, ty, idx)
    }
}

fn gc_resource_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    resource: u32,
    handle: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, resource, handle);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let ty = TypeResourceTableIndex::from_u32(resource);
        let idx = gc_handles::unbox_handle_ref(store, instance, ty, handle)?;
        instance.resource_drop(store, ty, idx)
    }
}

fn gc_resource_transfer(
    store: &mut dyn VMStore,
    instance: Instance,
    flags: u32,
    src: u32,
    src_table: u32,
    dst_table: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, flags, src, src_table, dst_table);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let op = flags & GC_RESOURCE_TRANSFER_OP_MASK;
        let src_gc = (flags & GC_RESOURCE_TRANSFER_SRC_GC) != 0;
        let dst_gc = (flags & GC_RESOURCE_TRANSFER_DST_GC) != 0;
        let src_ty = TypeResourceTableIndex::from_u32(src_table);
        let dst_ty = TypeResourceTableIndex::from_u32(dst_table);

        let src_idx = if src_gc {
            gc_handles::unbox_handle_ref(store, instance, src_ty, src)?
        } else {
            src
        };

        let dst_val = {
            let (_, store_opaque) = store.resource_limiter_and_store_opaque();
            match op {
                GC_RESOURCE_TRANSFER_OWN => {
                    instance.resource_transfer_own(store_opaque, src_idx, src_ty, dst_ty)?
                }
                GC_RESOURCE_TRANSFER_BORROW => {
                    instance.resource_transfer_borrow(store_opaque, src_idx, src_ty, dst_ty)?
                }
                GC_RESOURCE_TRANSFER_BORROW_TO_OWNER => {
                    return instance.resource_transfer_borrow_to_owner(
                        store_opaque,
                        src_idx,
                        src_ty,
                    );
                }
                _ => bail!("invalid gc resource transfer op {op}"),
            }
        };

        if dst_gc {
            gc_handles::box_handle_ref(store, instance, dst_ty, dst_val)
        } else {
            Ok(dst_val)
        }
    }
}

fn gc_handle_ref_index(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    handle: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, handle);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        gc_handles::unbox_any_handle_ref(store, instance, caller, handle)
    }
}

fn gc_handle_ref_new(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    index: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, index);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        gc_handles::box_new_handle_ref(store, instance, caller, index)
    }
}

fn gc_handle_ref_get(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    index: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, index);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        gc_handles::get_handle_ref_in_bounds(store, instance, caller, index)
    }
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
fn component_types<'a>(store: &'a mut dyn VMStore, instance: Instance) -> &'a ComponentTypes {
    let (_, store_opaque) = store.resource_limiter_and_store_opaque();
    instance.id().get(store_opaque).component().types()
}

#[cfg(feature = "component-model-async")]
fn gc_waitable_set_new(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        let idx = instance.waitable_set_new(store, caller)?;
        match gc_handles::box_async_handle_ref(store, instance, caller, idx) {
            Ok(raw) => Ok(raw),
            Err(e) => {
                let _ = instance.waitable_set_drop(store, caller, idx);
                Err(e)
            }
        }
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_waitable_set_wait(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    options: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, options, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts_mut(storage.cast::<crate::ValRaw>(), storage_len) };
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        let set = gc_handles::unbox_async_handle_ref(store, instance, caller, storage[0].get_externref())?;
        let (ordinal, handle, result) =
            instance.gc_waitable_set_wait(store, OptionsIndex::from_u32(options), set)?;
        let handle_ref = if handle == 0 {
            0
        } else {
            gc_handles::box_async_handle_ref(store, instance, caller, handle)?
        };
        storage[0] = crate::ValRaw::u32(ordinal);
        storage[1] = crate::ValRaw::u32(result);
        storage[2] = crate::ValRaw::externref(handle_ref);
        Ok(())
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_waitable_set_poll(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    options: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, options, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts_mut(storage.cast::<crate::ValRaw>(), storage_len) };
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        let set = gc_handles::unbox_async_handle_ref(store, instance, caller, storage[0].get_externref())?;
        let (ordinal, handle, result) =
            instance.gc_waitable_set_poll(store, OptionsIndex::from_u32(options), set)?;
        let handle_ref = if handle == 0 {
            0
        } else {
            gc_handles::box_async_handle_ref(store, instance, caller, handle)?
        };
        storage[0] = crate::ValRaw::u32(ordinal);
        storage[1] = crate::ValRaw::u32(result);
        storage[2] = crate::ValRaw::externref(handle_ref);
        Ok(())
    }
}

#[cfg(feature = "component-model-async")]
fn gc_waitable_set_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    set: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, set);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        let set_idx = gc_handles::unbox_async_handle_ref(store, instance, caller, set)?;
        instance.waitable_set_drop(store, caller, set_idx)
    }
}

#[cfg(feature = "component-model-async")]
fn gc_waitable_join(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    waitable: u32,
    set: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, waitable, set);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        let waitable_idx = gc_handles::unbox_async_handle_ref(store, instance, caller, waitable)?;
        let set_idx = if set == 0 {
            0
        } else {
            gc_handles::unbox_async_handle_ref(store, instance, caller, set)?
        };
        instance.waitable_join(store, caller, waitable_idx, set_idx)
    }
}

#[cfg(feature = "component-model-async")]
fn gc_subtask_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    task_id: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, task_id);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        let task_idx = gc_handles::unbox_async_handle_ref(store, instance, caller, task_id)?;
        instance.subtask_drop(store, caller, task_idx)
    }
}

#[cfg(feature = "component-model-async")]
fn gc_subtask_cancel(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    async_: u8,
    task_id: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, async_, task_id);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let caller = RuntimeComponentInstanceIndex::from_u32(caller_instance);
        let task_idx = gc_handles::unbox_async_handle_ref(store, instance, caller, task_id)?;
        instance.subtask_cancel(store, caller, async_ != 0, task_idx)
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_stream_new(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts_mut(storage.cast::<crate::ValRaw>(), storage_len) };
        let stream_ty = TypeStreamTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[stream_ty].instance;
        let pair = instance.stream_new(store, stream_ty)?;
        let (read_ref, write_ref) = match gc_handles::box_async_handle_ref_pair(
            store,
            instance,
            table_instance,
            &pair,
        ) {
            Ok(refs) => refs,
            Err(e) => {
                let _ = instance.stream_drop_readable(store, stream_ty, pair.read);
                let _ = store
                    .component_async_store()
                    .stream_drop_writable(instance, stream_ty, pair.write);
                return Err(e);
            }
        };
        storage[0] = crate::ValRaw::externref(read_ref);
        storage[1] = crate::ValRaw::externref(write_ref);
        Ok(())
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_stream_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, options, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts(storage.cast::<crate::ValRaw>(), storage_len) };
        let stream_ty = TypeStreamTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[stream_ty].instance;
        let stream = gc_handles::unbox_async_handle_ref(
            store,
            instance,
            table_instance,
            storage[0].get_externref(),
        )?;
        let (array_raw, offset, count) = match storage.len() {
            2 => (None, 0, storage[1].get_u32()),
            4 => (Some(storage[1].get_anyref()), storage[2].get_u32(), storage[3].get_u32()),
            n => bail!("unexpected gc.stream.read arg count {n}"),
        };
        store.component_async_store().gc_stream_read(
            instance,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            stream_ty,
            OptionsIndex::from_u32(options),
            stream,
            array_raw,
            offset,
            count,
        )
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_stream_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, options, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts(storage.cast::<crate::ValRaw>(), storage_len) };
        let stream_ty = TypeStreamTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[stream_ty].instance;
        let stream = gc_handles::unbox_async_handle_ref(
            store,
            instance,
            table_instance,
            storage[0].get_externref(),
        )?;
        let (array_raw, offset, count) = match storage.len() {
            2 => (None, 0, storage[1].get_u32()),
            4 => (Some(storage[1].get_anyref()), storage[2].get_u32(), storage[3].get_u32()),
            n => bail!("unexpected gc.stream.write arg count {n}"),
        };
        store.component_async_store().gc_stream_write(
            instance,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            stream_ty,
            OptionsIndex::from_u32(options),
            stream,
            array_raw,
            offset,
            count,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn gc_stream_cancel_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    reader: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, async_, reader);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let stream_ty = TypeStreamTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[stream_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, reader)?;
        instance.stream_cancel_read(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            stream_ty,
            async_ != 0,
            idx,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn gc_stream_cancel_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    writer: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, async_, writer);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let stream_ty = TypeStreamTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[stream_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, writer)?;
        instance.stream_cancel_write(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            stream_ty,
            async_ != 0,
            idx,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn gc_stream_drop_readable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    reader: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, reader);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let stream_ty = TypeStreamTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[stream_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, reader)?;
        instance.stream_drop_readable(store, stream_ty, idx)
    }
}

#[cfg(feature = "component-model-async")]
fn gc_stream_drop_writable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    writer: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, writer);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let stream_ty = TypeStreamTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[stream_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, writer)?;
        store.component_async_store().stream_drop_writable(instance, stream_ty, idx)
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_future_new(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts_mut(storage.cast::<crate::ValRaw>(), storage_len) };
        let future_ty = TypeFutureTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[future_ty].instance;
        let pair = instance.future_new(store, future_ty)?;
        let (read_ref, write_ref) = match gc_handles::box_async_handle_ref_pair(
            store,
            instance,
            table_instance,
            &pair,
        ) {
            Ok(refs) => refs,
            Err(e) => {
                let _ = instance.future_drop_readable(store, future_ty, pair.read);
                let _ = store
                    .component_async_store()
                    .future_drop_writable(instance, future_ty, pair.write);
                return Err(e);
            }
        };
        storage[0] = crate::ValRaw::externref(read_ref);
        storage[1] = crate::ValRaw::externref(write_ref);
        Ok(())
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_future_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, options, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts(storage.cast::<crate::ValRaw>(), storage_len) };
        let future_ty = TypeFutureTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[future_ty].instance;
        let future = gc_handles::unbox_async_handle_ref(
            store,
            instance,
            table_instance,
            storage[0].get_externref(),
        )?;
        let out_struct = match storage.len() {
            1 => None,
            2 => Some(storage[1].get_anyref()),
            n => bail!("unexpected gc.future.read arg count {n}"),
        };
        store.component_async_store().gc_future_read(
            instance,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            future_ty,
            OptionsIndex::from_u32(options),
            future,
            out_struct,
        )
    }
}

#[cfg(feature = "component-model-async")]
unsafe fn gc_future_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    options: u32,
    storage: *mut u8,
    storage_len: usize,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, options, storage, storage_len);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let storage = unsafe { slice::from_raw_parts(storage.cast::<crate::ValRaw>(), storage_len) };
        let future_ty = TypeFutureTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[future_ty].instance;
        let future = gc_handles::unbox_async_handle_ref(
            store,
            instance,
            table_instance,
            storage[0].get_externref(),
        )?;
        let val = match storage.len() {
            1 => None,
            2 => Some(storage[1]),
            n => bail!("unexpected gc.future.write arg count {n}"),
        };
        store.component_async_store().gc_future_write(
            instance,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            future_ty,
            OptionsIndex::from_u32(options),
            future,
            val,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn gc_future_cancel_read(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    reader: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, async_, reader);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let future_ty = TypeFutureTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[future_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, reader)?;
        instance.future_cancel_read(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            future_ty,
            async_ != 0,
            idx,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn gc_future_cancel_write(
    store: &mut dyn VMStore,
    instance: Instance,
    caller_instance: u32,
    ty: u32,
    async_: u8,
    writer: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, caller_instance, ty, async_, writer);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let future_ty = TypeFutureTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[future_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, writer)?;
        instance.future_cancel_write(
            store,
            RuntimeComponentInstanceIndex::from_u32(caller_instance),
            future_ty,
            async_ != 0,
            idx,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn gc_future_drop_readable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    reader: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, reader);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let future_ty = TypeFutureTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[future_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, reader)?;
        instance.future_drop_readable(store, future_ty, idx)
    }
}

#[cfg(feature = "component-model-async")]
fn gc_future_drop_writable(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    writer: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, writer);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let future_ty = TypeFutureTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[future_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, writer)?;
        store.component_async_store().future_drop_writable(instance, future_ty, idx)
    }
}

#[cfg(feature = "component-model-async")]
fn gc_error_context_new(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    options: u32,
    debug_msg: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, options, debug_msg);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let ec_ty = TypeComponentLocalErrorContextTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[ec_ty].instance;
        let idx = instance.gc_error_context_new(
            store,
            ec_ty,
            OptionsIndex::from_u32(options),
            debug_msg,
        )?;
        match gc_handles::box_async_handle_ref(store, instance, table_instance, idx) {
            Ok(raw) => Ok(raw),
            Err(e) => {
                let _ = instance.error_context_drop(store, ec_ty, idx);
                Err(e)
            }
        }
    }
}

#[cfg(feature = "component-model-async")]
fn gc_error_context_debug_message(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    options: u32,
    err_ctx: u32,
) -> Result<u32> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, options, err_ctx);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let ec_ty = TypeComponentLocalErrorContextTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[ec_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, err_ctx)?;
        store.component_async_store().gc_error_context_debug_message(
            instance,
            ec_ty,
            OptionsIndex::from_u32(options),
            idx,
        )
    }
}

#[cfg(feature = "component-model-async")]
fn gc_error_context_drop(
    store: &mut dyn VMStore,
    instance: Instance,
    _caller_instance: u32,
    ty: u32,
    err_ctx: u32,
) -> Result<()> {
    #[cfg(not(feature = "gc"))]
    {
        let _ = (store, instance, ty, err_ctx);
        bail!("GC support is disabled");
    }
    #[cfg(feature = "gc")]
    {
        let ec_ty = TypeComponentLocalErrorContextTableIndex::from_u32(ty);
        let table_instance = component_types(store, instance)[ec_ty].instance;
        let idx = gc_handles::unbox_async_handle_ref(store, instance, table_instance, err_ctx)?;
        instance.error_context_drop(store, ec_ty, idx)
    }
}

#[cfg(all(test, feature = "gc"))]
mod gc_strings_tests {
    use super::gc_strings::{
        GcStringBytes, MAX_STRING_BYTE_LENGTH, decode_and_validate_bytes, plan_transcode,
        validate_gc_string_byte_len,
    };
    use wasmtime_environ::component::{FixedEncoding, StringEncoding};

    #[test]
    fn codex_9_source_string_byte_len_limit() {
        // UTF-8 max is 2^31 - 1 bytes.
        assert_eq!(
            validate_gc_string_byte_len(MAX_STRING_BYTE_LENGTH as u32, 1).unwrap(),
            MAX_STRING_BYTE_LENGTH as u32
        );
        assert!(validate_gc_string_byte_len(1u32 << 31, 1).is_err());

        // UTF-16: 2^30 code units = 2^31 bytes exceeds MAX_STRING_BYTE_LENGTH
        // BEFORE shrinking transcode (Codex #9), even though UTF-8 output
        // would be <= 2^31 - 1.
        assert_eq!(
            validate_gc_string_byte_len((1u32 << 30) - 1, 2).unwrap(),
            (1u32 << 31) - 2
        );
        assert!(validate_gc_string_byte_len(1u32 << 30, 2).is_err());
        assert!(validate_gc_string_byte_len(u32::MAX, 2).is_err());
    }

    #[test]
    fn utf16_and_latin1_validation_and_transcode_plan() {
        let valid_utf16 = [0x41, 0x00, 0x3d, 0xd8, 0x00, 0xde]; // "A\u{10000}"
        let decoded = decode_and_validate_bytes(FixedEncoding::Utf16, &valid_utf16).unwrap();
        let (dst_fe, dst_len) = plan_transcode(&decoded, StringEncoding::Utf8).unwrap();
        assert!(matches!(dst_fe, FixedEncoding::Utf8));
        assert_eq!(dst_len, 5);

        // Lone surrogate must fail UTF-16 validation.
        let lone_surrogate = [0x00, 0xd8];
        assert!(decode_and_validate_bytes(FixedEncoding::Utf16, &lone_surrogate).is_err());
        // Odd byte count must fail UTF-16 validation.
        assert!(decode_and_validate_bytes(FixedEncoding::Utf16, &[0x41]).is_err());
        let (latin1_dst, latin1_len) =
            plan_transcode(&GcStringBytes::Latin1(b"hi\xff"), StringEncoding::Utf16).unwrap();
        assert!(matches!(latin1_dst, FixedEncoding::Utf16));
        assert_eq!(latin1_len, 6);
    }
}
