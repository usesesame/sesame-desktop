use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use webkit2gtk::glib::{ffi::GType, gobject_ffi as object};

#[link(name = "gtk-3")]
extern "C" {
    fn gtk_button_get_type() -> GType;
    fn gtk_button_accessible_get_type() -> GType;
    fn gtk_widget_class_set_accessible_type(class: *mut c_void, accessible: GType);
    fn gtk_widget_get_accessible(widget: *mut c_void) -> *mut c_void;
    fn gtk_widget_show(widget: *mut c_void);
    fn gtk_dialog_add_action_widget(dialog: *mut c_void, child: *mut c_void, response: c_int);
}

#[link(name = "atk-1.0")]
extern "C" {
    fn atk_action_get_type() -> GType;
    fn atk_action_get_n_actions(action: *mut c_void) -> c_int;
}

#[repr(C)]
struct ActionInterface {
    parent: object::GTypeInterface,
    invoke: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    count: unsafe extern "C" fn(*mut c_void) -> c_int,
}

unsafe extern "C" fn refuse(_: *mut c_void, _: c_int) -> c_int {
    0
}

unsafe extern "C" fn no_actions(_: *mut c_void) -> c_int {
    0
}

unsafe extern "C" fn disable_actions(interface: *mut c_void, _: *mut c_void) {
    let interface = interface.cast::<ActionInterface>();
    unsafe {
        (*interface).invoke = refuse;
        (*interface).count = no_actions;
    }
}

unsafe fn subtype(parent: GType, name: &CStr, init: object::GClassInitFunc) -> GType {
    let mut query = std::mem::MaybeUninit::uninit();
    unsafe {
        object::g_type_query(parent, query.as_mut_ptr());
        let query = query.assume_init();
        object::g_type_register_static_simple(
            parent,
            name.as_ptr(),
            query.class_size,
            init,
            query.instance_size,
            None,
            0,
        )
    }
}

unsafe extern "C" fn configure_button(class: *mut c_void, _: *mut c_void) {
    unsafe {
        let accessible = subtype(
            gtk_button_accessible_get_type(),
            c"SesameApprovalAccessible",
            None,
        );
        if accessible == 0 {
            return;
        }
        let info = object::GInterfaceInfo {
            interface_init: Some(disable_actions),
            interface_finalize: None,
            interface_data: null_mut(),
        };
        object::g_type_add_interface_static(accessible, atk_action_get_type(), &info);
        gtk_widget_class_set_accessible_type(class, accessible);
    }
}

pub(super) unsafe fn add(dialog: *mut c_void, label: &CStr, response: c_int) -> bool {
    static TYPE: OnceLock<GType> = OnceLock::new();
    let kind = *TYPE.get_or_init(|| unsafe {
        subtype(
            gtk_button_get_type(),
            c"SesameApprovalButton",
            Some(configure_button),
        )
    });
    if kind == 0 {
        return false;
    }
    unsafe {
        let button: *mut c_void =
            object::g_object_new(kind, c"label".as_ptr(), label.as_ptr(), null::<c_char>()).cast();
        if button.is_null() {
            return false;
        }
        gtk_dialog_add_action_widget(dialog, button, response);
        let accessible = gtk_widget_get_accessible(button);
        if accessible.is_null() || atk_action_get_n_actions(accessible) != 0 {
            return false;
        }
        gtk_widget_show(button);
    }
    true
}
