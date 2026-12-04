use quartz_data::rules::write::test_support::ValidationFixture;
use quartz_domain::capture::UtcInstant;
use quartz_protocol as wire;
#[test]
fn validation_uses_live_category_references_and_marks_installed_conflict_locations_as_unavailable()
{
    use crate::persistence::dispatch::WriteRequest;
    let mut fixture = ValidationFixture::new();
    let source = "format='quartz-rules/1'\n[set]\nkey='user.category'\nkind='classification'\nname='Category'\n[[rule]]\nid='one'\nlabel='Label'\ncategory='builtin:development'\nwhen=[{field='app.exe_name',op='equals',value='code.exe'}]\n";
    assert!(
        fixture
            .validate("user.category", 0, source)
            .expect("known category")
            .valid
    );
    let uuid = quartz_domain::categories::builtin_uuid(
        quartz_domain::categories::BuiltinCategory::Development,
    )
    .0;
    let archive = WriteRequest::decode(
        wire::Op::CategoriesArchive,
        serde_json::json!({"uuid":uuid,"archived":true}),
    )
    .expect("archive request");
    archive
        .execute(
            &mut fixture.store,
            UtcInstant::try_from(0).expect("UTC"),
            None,
            &mut fixture.registry,
        )
        .expect("archive");
    fixture
        .registry
        .refresh_category_references(&mut fixture.store)
        .expect("current references");
    let response = fixture
        .validate("user.category", 0, source)
        .expect("archived reference diagnostic");
    assert!(!response.valid);
    assert!(
        response
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "E-RULE-REF"
                && diagnostic.path == "rule[0].category")
    );
    let overlay = "format='quartz-rules/1'\n[set]\nkey='user.first'\nkind='classification'\nname='Overlay'\nparent='builtin.classification'\n[[override]]\ntarget='builtin.classification/vscode'\nlabel='Override'\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='code.exe'}]\n";
    fixture.edit("user.first", 0, overlay);
    let conflict = fixture
        .validate(
            "user.second",
            0,
            &overlay.replace("user.first", "user.second"),
        )
        .expect("tree conflict");
    assert!(!conflict.valid);
    assert!(conflict.diagnostics.iter().any(
            |diagnostic| diagnostic.code == "E-RULE-CONFLICT" && diagnostic.location.is_some()
        ));
    let earlier = fixture
        .validate("user.aaa", 0, &overlay.replace("user.first", "user.aaa"))
        .expect("conflict reported at installed set");
    assert!(earlier.diagnostics.iter().any(
            |diagnostic| diagnostic.code == "E-RULE-CONFLICT" && diagnostic.location.is_none()
        ));
}
