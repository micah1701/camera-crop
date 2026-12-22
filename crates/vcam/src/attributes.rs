//! `IMFAttributes` for our COM objects, forwarded to a real attribute store
//! (what VCamSample's `CBaseAttributes` does). Calls go straight through the vtable.

/// Raw pointer behind a `Ref<T>` parameter (it is a transparent wrapper around one).
pub fn raw_ref<T: windows_core::Interface>(r: &windows_core::Ref<T>) -> *mut core::ffi::c_void {
    match r.ok() {
        Ok(i) => windows_core::Interface::as_raw(i),
        Err(_) => std::ptr::null_mut(),
    }
}

macro_rules! delegate_attributes {
    ($impl_ty:ty, $field:ident) => {
        impl windows::Win32::Media::MediaFoundation::IMFAttributes_Impl for $impl_ty {
            fn GetItem(&self, k: *const windows_core::GUID, v: *mut windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).GetItem)(windows_core::Interface::as_raw(a), k, v).ok() }
            }
            fn GetItemType(&self, k: *const windows_core::GUID) -> windows_core::Result<windows::Win32::Media::MediaFoundation::MF_ATTRIBUTE_TYPE> {
                let a = &self.$field;
                let mut out = Default::default();
                unsafe { (windows_core::Interface::vtable(a).GetItemType)(windows_core::Interface::as_raw(a), k, &mut out).ok()? };
                Ok(out)
            }
            fn CompareItem(&self, k: *const windows_core::GUID, v: *const windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows_core::Result<windows_core::BOOL> {
                let a = &self.$field;
                let mut out = Default::default();
                unsafe { (windows_core::Interface::vtable(a).CompareItem)(windows_core::Interface::as_raw(a), k, v, &mut out).ok()? };
                Ok(out)
            }
            fn Compare(&self, theirs: windows_core::Ref<windows::Win32::Media::MediaFoundation::IMFAttributes>, m: windows::Win32::Media::MediaFoundation::MF_ATTRIBUTES_MATCH_TYPE) -> windows_core::Result<windows_core::BOOL> {
                let a = &self.$field;
                let mut out = Default::default();
                unsafe { (windows_core::Interface::vtable(a).Compare)(windows_core::Interface::as_raw(a), $crate::attributes::raw_ref::<windows::Win32::Media::MediaFoundation::IMFAttributes>(&theirs), m, &mut out).ok()? };
                Ok(out)
            }
            fn GetUINT32(&self, k: *const windows_core::GUID) -> windows_core::Result<u32> {
                let a = &self.$field;
                let mut out = 0;
                unsafe { (windows_core::Interface::vtable(a).GetUINT32)(windows_core::Interface::as_raw(a), k, &mut out).ok()? };
                Ok(out)
            }
            fn GetUINT64(&self, k: *const windows_core::GUID) -> windows_core::Result<u64> {
                let a = &self.$field;
                let mut out = 0;
                unsafe { (windows_core::Interface::vtable(a).GetUINT64)(windows_core::Interface::as_raw(a), k, &mut out).ok()? };
                Ok(out)
            }
            fn GetDouble(&self, k: *const windows_core::GUID) -> windows_core::Result<f64> {
                let a = &self.$field;
                let mut out = 0.0;
                unsafe { (windows_core::Interface::vtable(a).GetDouble)(windows_core::Interface::as_raw(a), k, &mut out).ok()? };
                Ok(out)
            }
            fn GetGUID(&self, k: *const windows_core::GUID) -> windows_core::Result<windows_core::GUID> {
                let a = &self.$field;
                let mut out = Default::default();
                unsafe { (windows_core::Interface::vtable(a).GetGUID)(windows_core::Interface::as_raw(a), k, &mut out).ok()? };
                Ok(out)
            }
            fn GetStringLength(&self, k: *const windows_core::GUID) -> windows_core::Result<u32> {
                let a = &self.$field;
                let mut out = 0;
                unsafe { (windows_core::Interface::vtable(a).GetStringLength)(windows_core::Interface::as_raw(a), k, &mut out).ok()? };
                Ok(out)
            }
            fn GetString(&self, k: *const windows_core::GUID, buf: windows_core::PWSTR, size: u32, len: *mut u32) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).GetString)(windows_core::Interface::as_raw(a), k, buf, size, len).ok() }
            }
            fn GetAllocatedString(&self, k: *const windows_core::GUID, out: *mut windows_core::PWSTR, len: *mut u32) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).GetAllocatedString)(windows_core::Interface::as_raw(a), k, out, len).ok() }
            }
            fn GetBlobSize(&self, k: *const windows_core::GUID) -> windows_core::Result<u32> {
                let a = &self.$field;
                let mut out = 0;
                unsafe { (windows_core::Interface::vtable(a).GetBlobSize)(windows_core::Interface::as_raw(a), k, &mut out).ok()? };
                Ok(out)
            }
            fn GetBlob(&self, k: *const windows_core::GUID, buf: *mut u8, size: u32, len: *mut u32) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).GetBlob)(windows_core::Interface::as_raw(a), k, buf, size, len).ok() }
            }
            fn GetAllocatedBlob(&self, k: *const windows_core::GUID, buf: *mut *mut u8, size: *mut u32) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).GetAllocatedBlob)(windows_core::Interface::as_raw(a), k, buf, size).ok() }
            }
            fn GetUnknown(&self, k: *const windows_core::GUID, riid: *const windows_core::GUID, ppv: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).GetUnknown)(windows_core::Interface::as_raw(a), k, riid, ppv).ok() }
            }
            fn SetItem(&self, k: *const windows_core::GUID, v: *const windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetItem)(windows_core::Interface::as_raw(a), k, v).ok() }
            }
            fn DeleteItem(&self, k: *const windows_core::GUID) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).DeleteItem)(windows_core::Interface::as_raw(a), k).ok() }
            }
            fn DeleteAllItems(&self) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).DeleteAllItems)(windows_core::Interface::as_raw(a)).ok() }
            }
            fn SetUINT32(&self, k: *const windows_core::GUID, v: u32) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetUINT32)(windows_core::Interface::as_raw(a), k, v).ok() }
            }
            fn SetUINT64(&self, k: *const windows_core::GUID, v: u64) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetUINT64)(windows_core::Interface::as_raw(a), k, v).ok() }
            }
            fn SetDouble(&self, k: *const windows_core::GUID, v: f64) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetDouble)(windows_core::Interface::as_raw(a), k, v).ok() }
            }
            fn SetGUID(&self, k: *const windows_core::GUID, v: *const windows_core::GUID) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetGUID)(windows_core::Interface::as_raw(a), k, v).ok() }
            }
            fn SetString(&self, k: *const windows_core::GUID, v: &windows_core::PCWSTR) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetString)(windows_core::Interface::as_raw(a), k, *v).ok() }
            }
            fn SetBlob(&self, k: *const windows_core::GUID, buf: *const u8, size: u32) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetBlob)(windows_core::Interface::as_raw(a), k, buf, size).ok() }
            }
            fn SetUnknown(&self, k: *const windows_core::GUID, v: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).SetUnknown)(windows_core::Interface::as_raw(a), k, $crate::attributes::raw_ref::<windows_core::IUnknown>(&v)).ok() }
            }
            fn LockStore(&self) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).LockStore)(windows_core::Interface::as_raw(a)).ok() }
            }
            fn UnlockStore(&self) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).UnlockStore)(windows_core::Interface::as_raw(a)).ok() }
            }
            fn GetCount(&self) -> windows_core::Result<u32> {
                let a = &self.$field;
                let mut out = 0;
                unsafe { (windows_core::Interface::vtable(a).GetCount)(windows_core::Interface::as_raw(a), &mut out).ok()? };
                Ok(out)
            }
            fn GetItemByIndex(&self, i: u32, k: *mut windows_core::GUID, v: *mut windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).GetItemByIndex)(windows_core::Interface::as_raw(a), i, k, v).ok() }
            }
            fn CopyAllItems(&self, dest: windows_core::Ref<windows::Win32::Media::MediaFoundation::IMFAttributes>) -> windows_core::Result<()> {
                let a = &self.$field;
                unsafe { (windows_core::Interface::vtable(a).CopyAllItems)(windows_core::Interface::as_raw(a), $crate::attributes::raw_ref::<windows::Win32::Media::MediaFoundation::IMFAttributes>(&dest)).ok() }
            }
        }
    };
}

/// A fresh, empty attribute store.
pub fn new_store() -> windows_core::Result<windows::Win32::Media::MediaFoundation::IMFAttributes> {
    let mut a = None;
    unsafe { windows::Win32::Media::MediaFoundation::MFCreateAttributes(&mut a, 8)? };
    a.ok_or_else(|| windows_core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))
}
