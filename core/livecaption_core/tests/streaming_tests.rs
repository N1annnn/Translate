use livecaption_core::{audio::Segmenter,config::Settings,direct,engine::LiveState,providers::{Processes,speech_request_parameters},queue::LatestQueue,text::{Caption,Context,Term}};
use std::{collections::VecDeque, time::Duration};

fn caption(seq:u64)->Caption {Caption{session_id:"synthetic".into(),sequence:seq,start_seconds:0.0,end_seconds:1.0,source:"안녕하세요".into(),translation:"你好".into(),language:"ko".into(),speech_model:"unit".into(),translation_model:"unit".into(),speech_ms:0.0,translation_ms:0.0,end_to_end_ms:0.0,source_device:"unit".into()}}

#[test]
fn drafts_begin_early_share_sequence_and_do_not_finalize_on_silence(){
    let settings=Settings{local_translation_engine:"hy".into(),segment_seconds:2.4,silence_seconds:0.24,..Settings::default()};
    let mut segmenter=Segmenter::new(settings);assert!(segmenter.push(&vec![0.0;16000]).is_empty());
    let drafts=segmenter.push(&vec![0.1;16000]);assert!(drafts.len()>=2);assert!(drafts.iter().all(|s|s.partial && s.sequence==1));
    assert!(drafts[0].end_seconds-drafts[0].start_seconds<0.6);
    let final_segments=segmenter.push(&vec![0.0;6400]);let finals:Vec<_>=final_segments.iter().filter(|s|!s.partial).collect();assert_eq!(finals.len(),1);assert_eq!(finals[0].sequence,1);
    assert!(segmenter.push(&vec![0.0;16000]).is_empty());
}
#[test]
fn ranked_queue_preserves_final_under_draft_pressure(){
    let q=LatestQueue::new(2);let rank=|v:&(u64,bool)|u8::from(!v.1);
    q.push_ranked((1,true),rank);q.push_ranked((1,false),rank);q.push_ranked((2,true),rank);
    assert_eq!(q.latest_ranked(Duration::ZERO,rank),Some((1,false)));assert_eq!(q.latest_ranked(Duration::ZERO,rank),Some((2,true)));
    assert_eq!(q.stats().1,0);assert_eq!(q.revisions(),1);q.close();q.push_ranked((3,false),rank);assert_eq!(q.latest_ranked(Duration::ZERO,rank),None);
    let q=LatestQueue::new(1);q.push_ranked((1,false),rank);q.push_ranked((2,true),rank);assert_eq!(q.latest_ranked(Duration::ZERO,rank),Some((1,false)));
}
#[test]
fn draft_revision_is_not_completion_and_stale_stream_cannot_overwrite_final(){
    let mut state=LiveState::default();state.update_translation_preview(caption(1));state.update_translation_preview(caption(2));state.update_translation_preview(caption(1));
    assert_eq!(state.translation_preview.as_ref().unwrap().sequence,2);assert!(state.captions.is_empty());
    state.complete_caption(caption(2));state.update_translation_preview(caption(2));assert!(state.translation_preview.is_none());assert_eq!(state.captions.len(),1);
    state.update_translation_preview(caption(3));assert!(livecaption_core::native_overlay::subtitle_caption(&state).unwrap().translation.starts_with("暫譯："));
    let mut context=Context::new(100);context.clone().deduplicate("중복 문장",0.0,1.0);assert_eq!(context.deduplicate("중복 문장",0.0,1.0),"중복 문장");
}
#[test]
fn acoustic_context_is_bounded_and_long_audio_is_not_truncated(){
    let settings=Settings::default();
    let value=|n,key|speech_request_parameters(&settings,n,"ko").into_iter().find(|(k,_)|*k==key).unwrap().1;
    assert_eq!(value(5120,"audio_ctx"),"512");assert_eq!(value(38400,"audio_ctx"),"512");assert_eq!(value(16000*12,"audio_ctx"),"768");assert_eq!(value(16000*20,"audio_ctx"),"0");assert_eq!(value(16000,"language"),"ko");
    assert_eq!(value(16000,"temperature_inc"),"0");
    assert!(!livecaption_core::providers::speech_text_usable(&"지금 ".repeat(150),10240));
    assert!(livecaption_core::providers::speech_text_usable("잠시 기다려 주세요.",16000));
}
#[test]
fn glossary_keeps_korean_verb_and_provides_name_as_data(){
    let term=Term{source:"지우".into(),target:"Jiwoo".into(),language:"ko".into(),topic:"name".into(),profile:"unit".into()};
    assert!(!direct::glossary_matches("이거 지우지 마세요.",&term,"ko"));assert!(direct::glossary_matches("지우가 말했어요.",&term,"ko"));
    let prompt=direct::prompt("지우가 말했어요.","ko",&[term],&VecDeque::new());assert!(prompt.ends_with("지우가 말했어요."));assert!(prompt.contains("지우 翻譯成 Jiwoo"));
}
#[test]
fn sse_publishes_deltas_but_requires_successful_complete_finish(){
    let input="data: {\"choices\":[{\"delta\":{\"content\":\"請\"},\"finish_reason\":null}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"稍等\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n";
    let mut chunks=Vec::new();assert_eq!(direct::read_stream(input.as_bytes(),&Processes::new(),&mut |s|chunks.push(s.to_owned())).unwrap(),"請稍等");assert_eq!(chunks,vec!["請","請稍等"]);
    assert!(direct::read_stream(input.replace("stop","length").as_bytes(),&Processes::new(),&mut |_|{}).is_err());
    assert!(direct::read_stream(input.replace("data: [DONE]","").as_bytes(),&Processes::new(),&mut |_|{}).is_err());
    let processes=Processes::new();processes.stop();assert!(direct::read_stream(input.as_bytes(),&processes,&mut |_|{}).is_err());
    assert!(direct::read_stream(vec![b'x';65538].as_slice(),&Processes::new(),&mut |_|{}).is_err());
}

#[test]
fn direct_link_requires_user_license_preserves_preferences_and_backs_up(){
    let root=std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/streaming-tests").join(format!("{}",chrono::Utc::now().timestamp_nanos_opt().unwrap()));
    let model=root.join("runtime-data/models/hy-mt1.5-1.8b");let runtime=root.join(format!("runtime-data/models/translation-runtime-{}-cpu",direct::RUNTIME_VERSION));let target=root.join("target-data");
    for p in [&model,&runtime,&target]{std::fs::create_dir_all(p).unwrap();}
    std::fs::write(model.join(direct::MODEL_NAME),b"fixture, not real model").unwrap();std::fs::write(model.join("License.txt"),b"fixture license").unwrap();std::fs::write(runtime.join("llama-server.exe"),b"fixture, not engine").unwrap();
    let mut s=Settings{local_translation_engine:"hy".into(),light_theme:true,save_history:false,..Settings::default()};s.save(&target).unwrap();
    assert!(livecaption_core::offline::link_existing(&mut s,&target,&root).is_err());assert!(!s.hy_license_accepted);assert!(s.hy_model_path.is_empty());
    s.hy_license_accepted=true;livecaption_core::offline::link_existing(&mut s,&target,&root).unwrap();assert!(livecaption_core::offline::status(&s,&target).ready);assert!(s.light_theme && !s.save_history);
    assert!(std::fs::read_dir(&target).unwrap().flatten().any(|p|p.file_name().to_string_lossy().starts_with("settings.before-direct-link-")));
}
