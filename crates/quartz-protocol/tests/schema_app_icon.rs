use quartz_protocol::{Op, Role, client_request::CoreRequest as _};
use quartz_schema::app_icon::AppIconRequest;
use quartz_schema::query::ApplicationId;
#[test]
fn app_icon_is_ui_only_and_rejects_extra_fields() {
    assert!(Role::Ui.authorize(Op::AppIcon).is_ok());
    for role in [Role::Cli, Role::Browser, Role::External, Role::Mcp] {
        assert!(role.authorize(Op::AppIcon).is_err());
    }
    let request = AppIconRequest {
        app_id: ApplicationId(42),
    };
    assert_eq!(
        request.body().expect("body"),
        serde_json::json!({"app_id":42})
    );
    assert!(
        serde_json::from_value::<AppIconRequest>(
            serde_json::json!({"app_id":42,"path":"foreign.exe"})
        )
        .is_err()
    );
}
