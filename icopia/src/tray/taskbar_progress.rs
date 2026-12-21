//! Windows taskbar button progress overlay (`ITaskbarList3`) using Win32 COM directly.
//! Never fails or panics; silently no-ops if COM or Explorer taskbar is unavailable.
use std::cell::RefCell;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::HWND;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarState {
    None,
    Indeterminate,
    Normal,
    Paused,
    Error,
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_TASKBAR_LIST: Guid = Guid {
    data1: 0x56FD_F344,
    data2: 0xFD6D,
    data3: 0x11D0,
    data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
};

const IID_ITASKBAR_LIST3: Guid = Guid {
    data1: 0xEA1A_FB91,
    data2: 0x9E28,
    data3: 0x4B86,
    data4: [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF],
};

const CLSCTX_INPROC_SERVER: u32 = 1;
const COINIT_APARTMENTTHREADED: u32 = 2;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *mut c_void, dw_coinit: u32) -> i32;
    fn CoCreateInstance(
        rclsid: *const Guid,
        punk_outer: *mut c_void,
        dw_cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
}

struct TaskbarList(*mut c_void);

impl TaskbarList {
    fn create() -> Option<Self> {
        unsafe {
            let _ = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            let mut ptr: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_TASKBAR_LIST,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ITASKBAR_LIST3,
                &mut ptr,
            );
            if hr < 0 || ptr.is_null() {
                return None;
            }
            let vtable = *(ptr as *const *const *const c_void);
            let hr_init: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(*vtable.add(3));
            if hr_init(ptr) < 0 {
                let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtable.add(2));
                release(ptr);
                return None;
            }
            Some(TaskbarList(ptr))
        }
    }

    fn set(&self, hwnd: HWND, state: TaskbarState, done: u64, total: u64) {
        let flags: u32 = match state {
            TaskbarState::None => 0x0,
            TaskbarState::Indeterminate => 0x1,
            TaskbarState::Normal => 0x2,
            TaskbarState::Error => 0x4,
            TaskbarState::Paused => 0x8,
        };
        unsafe {
            let vtable = *(self.0 as *const *const *const c_void);
            let set_state: extern "system" fn(*mut c_void, HWND, u32) -> i32 = std::mem::transmute(*vtable.add(10));
            let _ = set_state(self.0, hwnd, flags);
            if matches!(state, TaskbarState::Normal | TaskbarState::Paused | TaskbarState::Error) && total > 0 {
                let set_val: extern "system" fn(*mut c_void, HWND, u64, u64) -> i32 = std::mem::transmute(*vtable.add(9));
                let _ = set_val(self.0, hwnd, done.min(total), total);
            }
        }
    }
}

impl Drop for TaskbarList {
    fn drop(&mut self) {
        unsafe {
            let vtable = *(self.0 as *const *const *const c_void);
            let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtable.add(2));
            release(self.0);
        }
    }
}

thread_local! {
    static INSTANCE: RefCell<Option<Option<TaskbarList>>> = const { RefCell::new(None) };
}

/// Updates the taskbar progress indicator for `hwnd` on the UI thread.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn set_progress(hwnd: HWND, state: TaskbarState, done: u64, total: u64) {
    INSTANCE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let tb = slot.get_or_insert_with(TaskbarList::create);
        if let Some(t) = tb {
            t.set(hwnd, state, done, total);
        }
    });
}
