//! Carbon 全局热键注册。
//!
//! 用 `RegisterEventHotKey` 注册系统级快捷键——这条路**不需要辅助功能/输入监控权限**，
//! 事件由 Carbon 事件分派器送到 app 的 application event target，Cocoa 的 run loop 会一并处理。
//!
//! 快捷键只在 `w11cursor menu`（菜单栏常驻 App）运行时有效。

use std::ffi::c_void;
use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct EventHotKeyID {
    pub signature: u32,
    pub id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

type EventHandlerProc = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyID,
        in_target: *mut c_void,
        in_options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn InstallEventHandler(
        in_target: *mut c_void,
        in_handler: Option<EventHandlerProc>,
        in_num_types: usize,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn GetEventParameter(
        in_event: *mut c_void,
        in_name: u32,
        in_desired_type: u32,
        out_actual_type: *mut u32,
        in_buffer_size: usize,
        out_actual_size: *mut usize,
        out_data: *mut c_void,
    ) -> i32;
}

const CLASS_KEYBOARD: u32 = 0x6b65_7962; // 'keyb'
const KIND_HOTKEY_PRESSED: u32 = 5;
const PARAM_DIRECT_OBJECT: u32 = 0x2d2d_2d2d; // '----'
const TYPE_HOTKEY_ID: u32 = 0x686b_6964; // 'hkid'
const SIGNATURE: u32 = 0x5731_3143; // 'W11C'

pub const MOD_SHIFT: u32 = 0x0200;
pub const MOD_OPTION: u32 = 0x0800;
pub const MOD_CONTROL: u32 = 0x1000;

static CALLBACK: OnceLock<fn(u32)> = OnceLock::new();

extern "C" fn trampoline(_call_ref: *mut c_void, event: *mut c_void, _user: *mut c_void) -> i32 {
    let mut hotkey = EventHotKeyID { signature: 0, id: 0 };
    let status = unsafe {
        GetEventParameter(
            event,
            PARAM_DIRECT_OBJECT,
            TYPE_HOTKEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            &mut hotkey as *mut _ as *mut c_void,
        )
    };
    if status == 0 {
        if let Some(callback) = CALLBACK.get() {
            callback(hotkey.id);
        }
    }
    0
}

/// 注册一组热键。`bindings` 里是 (id, macOS 虚拟键码, 修饰键)。
pub fn install(callback: fn(u32), bindings: &[(u32, u32, u32)]) -> anyhow::Result<()> {
    let _ = CALLBACK.set(callback);
    unsafe {
        let target = GetApplicationEventTarget();
        if target.is_null() {
            anyhow::bail!("拿不到 application event target");
        }
        let spec = EventTypeSpec {
            event_class: CLASS_KEYBOARD,
            event_kind: KIND_HOTKEY_PRESSED,
        };
        let mut handler_ref: *mut c_void = std::ptr::null_mut();
        let status = InstallEventHandler(
            target,
            Some(trampoline),
            1,
            &spec,
            std::ptr::null_mut(),
            &mut handler_ref,
        );
        if status != 0 {
            anyhow::bail!("InstallEventHandler 失败：{status}");
        }
        for (id, code, modifiers) in bindings {
            let mut ref_out: *mut c_void = std::ptr::null_mut();
            let status = RegisterEventHotKey(
                *code,
                *modifiers,
                EventHotKeyID {
                    signature: SIGNATURE,
                    id: *id,
                },
                target,
                0,
                &mut ref_out,
            );
            if status != 0 {
                anyhow::bail!("RegisterEventHotKey(id={id}) 失败：{status}（可能被别的 App 占用）");
            }
        }
    }
    Ok(())
}
