use aks_core::{KnowledgeService,DEFAULT_SPACE};
use aks_domain::*;
use aks_embedding::HashEmbedding;
use aks_sqlite::SqliteStore;
use serde_json::json;
use std::sync::Arc;
fn service()->KnowledgeService{KnowledgeService::new(Arc::new(SqliteStore::memory().unwrap()),vec![Arc::new(HashEmbedding::default()),Arc::new(HashEmbedding::alternate())]).unwrap()}
fn p(role:Role,ns:&str)->Principal{Principal{id:format!("{role:?}"),namespace:ns.into(),role}}
fn data(title:&str,content:&str)->CreateObject{CreateObject{kind:"note".into(),schema_version:1,title:title.into(),content:content.into(),metadata:json!({}),sensitivity:Sensitivity::Restricted,evidence:vec![],valid_from:None,valid_until:None}}
fn approve(s:&KnowledgeService,p:&Principal,id:Id,title:&str)->u64{s.approve_projection(p,id,ApproveProjection{expected_revision:1,title:title.into(),summary:format!("Reviewed {title}" )}).unwrap().source_revision}
fn query(text:&str)->SearchRequest{SearchRequest{query:text.into(),space_id:None,kind:None,limit:None,mode:Some(SearchMode::Lexical)}}
#[test]fn private_objects_do_not_escape(){let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");let id=s.create(&owner,data("private","secretneedle")).unwrap().id();assert!(matches!(s.read(&cloud,id),Err(Error::NotFound)));assert!(s.search(&cloud,query("secretneedle")).unwrap().is_empty());assert!(s.list(&cloud,100).unwrap().is_empty());approve(&s,&owner,id,"released");let view=s.read(&cloud,id).unwrap();assert!(matches!(view,ObjectView::Projected{..}));assert!(!serde_json::to_string(&view).unwrap().contains("secretneedle"));assert!(s.search(&cloud,query("secretneedle")).unwrap().is_empty());assert_eq!(s.search(&cloud,query("released")).unwrap().len(),1);assert!(matches!(s.history(&cloud,id,1),Err(Error::Forbidden)));}
#[test]fn edit_revokes_projection_and_stale_writes_fail(){let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");let local=p(Role::LocalAi,"test");let id=s.create(&owner,data("private","original")).unwrap().id();approve(&s,&owner,id,"summary");assert!(matches!(s.edit(&local,id,EditObject{expected_revision:1,data:data("private","new")}),Err(Error::Conflict)));s.edit(&local,id,EditObject{expected_revision:2,data:data("private","new")}).unwrap();assert!(matches!(s.read(&cloud,id),Err(Error::NotFound)));assert_eq!(s.history(&owner,id,1).unwrap().object.content,"original");assert_eq!(s.audit(&owner,10).unwrap().len(),3);}
#[test]fn cloud_move_only_changes_projected_vectors(){let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");let a=s.create(&owner,data("one","secret apple")).unwrap().id();let b=s.create(&owner,data("two","secret orange")).unwrap().id();approve(&s,&owner,a,"alpha");approve(&s,&owner,b,"beta");let req=MoveRequest{expected_revision:2,target_id:b,space_id:DEFAULT_SPACE.into(),direction:MoveDirection::Towards,strength:0.2,dry_run:true};let dry=s.move_object(&cloud,a,req.clone()).unwrap();assert_eq!(dry.revision,2);let mut req=req;req.dry_run=false;let r=s.move_object(&cloud,a,req).unwrap();assert_eq!(r.revision,3);assert!(r.similarity_after>=r.similarity_before-1e-5);let old=s.history(&owner,a,2).unwrap();let new=s.history(&owner,a,3).unwrap();assert_eq!(old.object.content,new.object.content);let raw=|x:&Snapshot|x.vectors.iter().find(|v|v.representation==Representation::Raw).unwrap().adaptive.clone();assert_eq!(raw(&old),raw(&new));assert_eq!(old.vectors[1].base,new.vectors[1].base);}
#[test]fn namespace_and_role_isolation(){let s=service();let a=p(Role::Owner,"a");let b=p(Role::Owner,"b");let reader=p(Role::Reader,"a");let local=p(Role::LocalAi,"a");let id=s.create(&a,data("title","text")).unwrap().id();assert!(matches!(s.read(&b,id),Err(Error::NotFound)));assert!(s.search(&b,query("title")).unwrap().is_empty());assert!(matches!(s.create(&reader,data("a","b")),Err(Error::Forbidden)));assert!(matches!(s.move_object(&local,id,MoveRequest{expected_revision:1,target_id:id,space_id:DEFAULT_SPACE.into(),direction:MoveDirection::Towards,strength:0.1,dry_run:false}),Err(Error::Forbidden)));}
#[test]fn custom_schema_spaces_and_restore(){let s=service();let owner=p(Role::Owner,"test");s.register_schema(&owner,Schema{kind:"theorem".into(),version:1,required_metadata:vec!["status".into()],description:"test".into()}).unwrap();let mut d=data("Theorem","statement");d.kind="theorem".into();assert!(matches!(s.create(&owner,d.clone()),Err(Error::Invalid(_))));d.metadata=json!({"status":"conjecture"});let id=s.create(&owner,d).unwrap().id();s.register_space(&owner,"lexical-wide-v1").unwrap();s.reindex(&owner,id,RevisionRequest{expected_revision:1}).unwrap();assert_eq!(s.history(&owner,id,2).unwrap().vectors.len(),2);s.archive(&owner,id,RevisionRequest{expected_revision:2}).unwrap();assert!(matches!(s.read(&owner,id),Err(Error::NotFound)));s.restore(&owner,id,RestoreRequest{expected_revision:3,from_revision:1}).unwrap();assert!(s.read(&owner,id).is_ok());}
#[test]fn raw_edges_not_visible_to_cloud(){let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");let a=s.create(&owner,data("a","a")).unwrap().id();let b=s.create(&owner,data("b","b")).unwrap().id();approve(&s,&owner,a,"first");approve(&s,&owner,b,"second");s.relate(&owner,a,CreateRelation{expected_revision:2,target:b,kind:"secret_relation".into()}).unwrap();assert!(s.relations(&cloud,a).unwrap().is_empty());let e=s.relate(&cloud,a,CreateRelation{expected_revision:3,target:b,kind:"related".into()}).unwrap();assert_eq!(s.relations(&cloud,a).unwrap().len(),1);s.remove_relation(&cloud,a,e.id,RevisionRequest{expected_revision:4}).unwrap();assert!(s.relations(&cloud,a).unwrap().is_empty());assert_eq!(s.relations(&owner,a).unwrap().len(),1);}
#[test]fn persisted_state_survives_reopen(){let path=std::env::temp_dir().join(format!("aks-test-{}.sqlite3",Id::new_v4()));let owner=p(Role::Owner,"persist");let id;{let s=KnowledgeService::new(Arc::new(SqliteStore::open(&path).unwrap()),vec![Arc::new(HashEmbedding::default())]).unwrap();id=s.create(&owner,data("persistent","content")).unwrap().id();}{let s=KnowledgeService::new(Arc::new(SqliteStore::open(&path).unwrap()),vec![Arc::new(HashEmbedding::default())]).unwrap();assert!(s.read(&owner,id).is_ok());assert_eq!(s.audit(&owner,5).unwrap().len(),1);}let _=std::fs::remove_file(path);}
#[test]fn concurrent_revision_is_compare_and_swap(){let s=Arc::new(service());let owner=p(Role::Owner,"test");let id=s.create(&owner,data("a","a")).unwrap().id();let mut threads=vec![];for i in 0..2{let s=s.clone();let owner=owner.clone();threads.push(std::thread::spawn(move||s.edit(&owner,id,EditObject{expected_revision:1,data:data("a",&format!("new{i}"))})));}let results:Vec<_>=threads.into_iter().map(|t|t.join().unwrap()).collect();assert_eq!(results.iter().filter(|r|r.is_ok()).count(),1);assert_eq!(results.iter().filter(|r|matches!(r,Err(Error::Conflict))).count(),1);}
#[test]
fn import_validates_and_obeys_roles(){
    let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");
    let mut r=ImportRequest{name:"test.md".into(),media_type:"text/markdown".into(),text:"# Example\nSome text".into(),sensitivity:Sensitivity::Restricted};
    assert!(matches!(s.import_preview(&cloud,r.clone()),Err(Error::Forbidden)));
    assert_eq!(s.import_preview(&owner,r.clone()).unwrap().content,r.text);
    assert!(s.list(&owner,10).unwrap().is_empty());
    let id=s.import_text(&owner,r.clone()).unwrap().id();assert!(s.read(&owner,id).is_ok());
    r.media_type="application/json".into();assert!(matches!(s.import_text(&owner,r),Err(Error::Invalid(_))));
}
#[test]
fn event_cursor_and_archive_history_are_owner_only(){
    let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");let id=s.create(&owner,data("note","text")).unwrap().id();
    s.archive(&owner,id,RevisionRequest{expected_revision:1}).unwrap();
    let first=s.event_page(&owner,0,1).unwrap();assert_eq!(first.events.len(),1);
    let next=s.event_page(&owner,first.next_after,1).unwrap();assert_eq!(next.events[0].event.kind,"object.archived");assert!(next.next_after>first.next_after);
    assert!(s.event_page(&owner,next.next_after,10).unwrap().events.is_empty());
    assert_eq!(s.archived(&owner,10).unwrap()[0].id,id);
    assert_eq!(s.revision_list(&owner,id,None,10).unwrap()[0].revision,2);
    assert_eq!(s.revision_list(&owner,id,Some(2),10).unwrap()[0].revision,1);
    assert!(matches!(s.event_page(&cloud,0,10),Err(Error::Forbidden)));
    assert!(matches!(s.archived(&cloud,10),Err(Error::Forbidden)));
    assert!(matches!(s.revision_list(&cloud,id,None,10),Err(Error::Forbidden)));
}
#[test]
fn graph_respects_visibility_and_bounds(){
    let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");
    let a=s.create(&owner,data("a","a")).unwrap().id();let b=s.create(&owner,data("b","b")).unwrap().id();let c=s.create(&owner,data("c","c")).unwrap().id();
    approve(&s,&owner,a,"alpha");approve(&s,&owner,b,"beta");
    s.relate(&cloud,a,CreateRelation{expected_revision:2,target:b,kind:"related".into()}).unwrap();
    s.relate(&owner,b,CreateRelation{expected_revision:2,target:c,kind:"private".into()}).unwrap();
    let r=GraphRequest{root:a,depth:Some(3),limit:Some(10)};let g=s.graph(&cloud,r.clone()).unwrap();assert_eq!(g.nodes.len(),2);assert_eq!(g.edges.len(),1);
    let mut limited=r;limited.limit=Some(1);let g=s.graph(&cloud,limited).unwrap();assert!(g.truncated);assert!(g.edges.is_empty());
}
#[test]
fn temporal_search_filters_before_ranking(){
    let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");
    let mut d=data("term","term");d.valid_from=Some("2030-01-01T00:00:00Z".parse().unwrap());s.create(&owner,d).unwrap();
    let t:chrono::DateTime<chrono::Utc>="2029-01-01T00:00:00Z".parse().unwrap();assert!(s.search_at(&owner,query("term"),Some(t)).unwrap().is_empty());
    assert_eq!(s.search(&owner,query("term")).unwrap().len(),1);
    assert!(matches!(s.search_at(&cloud,query("term"),Some(t)),Err(Error::Forbidden)));
}
#[test]
fn reset_and_spatial_preserve_security(){
    let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");let a=s.create(&owner,data("a","a")).unwrap().id();approve(&s,&owner,a,"alpha");
    let r=ResetSemanticRequest{expected_revision:2,space_id:DEFAULT_SPACE.into(),representation:Representation::Raw};
    assert!(matches!(s.reset_semantics(&cloud,a,r.clone()),Err(Error::Forbidden)));
    assert_eq!(s.reset_semantics(&owner,a,r).unwrap(),3);
    let r=SpatialRequest{space_id:DEFAULT_SPACE.into(),limit:None};assert_eq!(s.spatial(&owner,r.clone()).unwrap().points.len(),1);assert!(matches!(s.spatial(&cloud,r),Err(Error::Forbidden)));
}
#[test]
fn old_projected_edges_do_not_reappear_after_new_release(){
    let s=service();let owner=p(Role::Owner,"test");let cloud=p(Role::CloudAi,"test");
    let a=s.create(&owner,data("a","a")).unwrap().id();let b=s.create(&owner,data("b","b")).unwrap().id();approve(&s,&owner,a,"alpha");approve(&s,&owner,b,"beta");
    s.relate(&cloud,a,CreateRelation{expected_revision:2,target:b,kind:"related".into()}).unwrap();assert_eq!(s.relations(&cloud,a).unwrap().len(),1);
    s.revoke_projection(&owner,b,RevisionRequest{expected_revision:2}).unwrap();
    s.approve_projection(&owner,b,ApproveProjection{expected_revision:3,title:"new beta".into(),summary:"new release".into()}).unwrap();
    assert!(s.relations(&cloud,a).unwrap().is_empty());
}

#[test]
fn restore_preserves_raw_edges_to_archived_targets() {
    let service = service();
    let owner = p(Role::Owner, "test");
    let reader = p(Role::Reader, "test");
    let source = service.create(&owner, data("source", "original")).unwrap().id();
    let target = service.create(&owner, data("target", "original")).unwrap().id();
    let edge = service.relate(&owner, source, CreateRelation {
        expected_revision: 1,
        target,
        kind: "references".into(),
    }).unwrap();
    service.approve_projection(&owner, source, ApproveProjection {
        expected_revision: 2,
        title: "Released".into(),
        summary: "Reviewed text".into(),
    }).unwrap();
    service.archive(&owner, target, RevisionRequest { expected_revision: 1 }).unwrap();
    service.archive(&owner, source, RevisionRequest { expected_revision: 3 }).unwrap();

    let restored = service.restore(&owner, source, RestoreRequest {
        expected_revision: 4,
        from_revision: 3,
    }).unwrap();
    assert_eq!(restored.id(), source);
    assert!(matches!(service.read(&reader, source), Err(Error::NotFound)));
    assert!(service.relations(&owner, source).unwrap().is_empty());

    service.restore(&owner, target, RestoreRequest {
        expected_revision: 2,
        from_revision: 1,
    }).unwrap();
    assert_eq!(service.relations(&owner, source).unwrap()[0].id, edge.id);
}

#[test]
fn lists_and_ranks_across_large_collections() {
    let service = service();
    let owner = p(Role::Owner, "test");
    let reader = p(Role::Reader, "test");
    let mut ids = Vec::new();
    for _ in 0..2050 {
        ids.push(service.create(&owner, data("needle", "background")).unwrap().id());
    }
    ids.sort_unstable();
    let last = *ids.last().unwrap();
    service.edit(&owner, last, EditObject {
        expected_revision: 1,
        data: data("needle", "exact"),
    }).unwrap();
    assert_eq!(service.list(&owner, 1).unwrap()[0].id(), last);
    assert_eq!(service.list(&owner, 100).unwrap().len(), 100);

    let mut request = query("needle exact");
    request.limit = Some(3);
    let hits = service.search(&owner, request).unwrap();
    assert_eq!(
        hits.iter().map(|hit| (hit.view.id(), hit.score)).collect::<Vec<_>>(),
        [(last, 1.0), (ids[0], 0.5), (ids[1], 0.5)]
    );
    assert!(service.search(&reader, query("needle")).unwrap().is_empty());

    for &id in &ids[..65] {
        approve(&service, &owner, id, "released");
    }
    assert_eq!(service.list(&reader, 1).unwrap()[0].id(), ids[64]);
    let mut request = query("released");
    request.limit = Some(100);
    assert_eq!(service.search(&reader, request).unwrap().len(), 65);

    let spatial = service.spatial(&owner, SpatialRequest {
        space_id: DEFAULT_SPACE.into(),
        limit: Some(5),
    }).unwrap();
    assert_eq!(spatial.points.len(), 5);
}
