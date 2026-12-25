//! Slice C (T-ST-05): `hap-ai` 内簡易 PNG プレビュー生成・マルチモーダルプロバイダ送信・VLM レビュー＆フォールバック検証テスト。

use std::sync::Arc;

use base64::Engine as _;
use hap_ai::{
    AiActivityKind, AiProviderError, AiToolMode, AiWorkflowState, AnthropicProvider, BlueprintDoor,
    BlueprintFloor, BlueprintRoom, BlueprintScope, BlueprintStair, BlueprintWindow, CardinalSide,
    CompileFloorplanBlueprintArgs, DetachedAiInput, DetachedReviewInput, DoorPreference,
    GeminiProvider, GridRect, ImageAttachment, InMemoryCredentialStore, LlmProvider, LlmRequest,
    LlmResponse, LlmToolCall, MockLlmProvider, OpenAiCompatibleProvider, PREVIEW_IMAGE_HEIGHT,
    PREVIEW_IMAGE_WIDTH, PendingProposal, ReviewerConfig, ThinkingEffort, TokenUsage, WindowStyle,
    assign_floor_room_codes, build_floorplan_legend_text, build_reviewer_input_report,
    compile_floorplan_blueprint, decode_rgb_png, execute_detached_ai_with_activities,
    execute_detached_review_with_activities, render_floorplan_preview_bundle,
};
use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::{empty_project, sample_two_story_house};
use hap_model::{
    Floor, FloorId, Mm, ModuleGrid, Point2, RoadEdge, Room, RoomId, RoomKind, StairCornerStyle,
    StairKind, StairTurnDirection,
};
use hap_validator::{
    ValidationConfig, ValidationProfile, score_floorplan_quality, validate_document,
};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn approve_review_response() -> LlmResponse {
    LlmResponse {
        raw_tool_json: String::new(),
        raw_questions_json: None,
        token_usage: TokenUsage {
            input_tokens: 120,
            output_tokens: 40,
        },
        tool_calls: vec![LlmToolCall {
            name: "review_floorplan".to_string(),
            arguments_json: json!({
                "verdict": "approve",
                "summary": "全体構成・動線・採光ともに良好です。",
                "actionable_issues": []
            })
            .to_string(),
        }],
        assistant_message: None,
        thinking_summary: None,
        citations: Vec::new(),
    }
}

fn build_valid_blueprint_args() -> CompileFloorplanBlueprintArgs {
    let f1 = BlueprintFloor {
        floor_index: 1,
        name: "1F".to_string(),
        rooms: vec![
            BlueprintRoom {
                key: "EN".to_string(),
                name: "玄関".to_string(),
                kind: RoomKind::Entrance,
                rects: vec![GridRect {
                    x: 2,
                    y: 0,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "TO".to_string(),
                name: "トイレ".to_string(),
                kind: RoomKind::Toilet,
                rects: vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "HL".to_string(),
                name: "1Fホール".to_string(),
                kind: RoomKind::Hallway,
                rects: vec![GridRect {
                    x: 0,
                    y: 2,
                    w: 4,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "WR".to_string(),
                name: "洗面".to_string(),
                kind: RoomKind::Washroom,
                rects: vec![GridRect {
                    x: 0,
                    y: 4,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "BT".to_string(),
                name: "浴室".to_string(),
                kind: RoomKind::Bathroom,
                rects: vec![GridRect {
                    x: 0,
                    y: 6,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "SC".to_string(),
                name: "収納".to_string(),
                kind: RoomKind::Storage,
                rects: vec![GridRect {
                    x: 2,
                    y: 6,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "LD".to_string(),
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                rects: vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 6,
                    h: 8,
                }],
                ceiling_height_override: None,
            },
        ],
        doors: vec![
            BlueprintDoor {
                from: "EXTERIOR".to_string(),
                to: "EN".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "EN".to_string(),
                to: "HL".to_string(),
                prefer: DoorPreference::OpenPassage,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "TO".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "LD".to_string(),
                prefer: DoorPreference::OpenPassage,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "WR".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "WR".to_string(),
                to: "BT".to_string(),
                prefer: DoorPreference::Sliding,
            },
            BlueprintDoor {
                from: "LD".to_string(),
                to: "SC".to_string(),
                prefer: DoorPreference::Hinged,
            },
        ],
        windows: vec![BlueprintWindow {
            room: "LD".to_string(),
            side: CardinalSide::South,
            style: WindowStyle::SweepWindow,
        }],
    };
    let f2 = BlueprintFloor {
        floor_index: 2,
        name: "2F".to_string(),
        rooms: vec![
            BlueprintRoom {
                key: "H2".to_string(),
                name: "2Fホール".to_string(),
                kind: RoomKind::Hallway,
                rects: vec![GridRect {
                    x: 0,
                    y: 2,
                    w: 4,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "CL".to_string(),
                name: "WIC".to_string(),
                kind: RoomKind::Storage,
                rects: vec![
                    GridRect {
                        x: 0,
                        y: 4,
                        w: 2,
                        h: 4,
                    },
                    GridRect {
                        x: 2,
                        y: 6,
                        w: 2,
                        h: 2,
                    },
                ],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "B2".to_string(),
                name: "子ども室".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 4,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "B1".to_string(),
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 6,
                    h: 8,
                }],
                ceiling_height_override: None,
            },
        ],
        doors: vec![
            BlueprintDoor {
                from: "H2".to_string(),
                to: "B1".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "H2".to_string(),
                to: "B2".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "H2".to_string(),
                to: "CL".to_string(),
                prefer: DoorPreference::Hinged,
            },
        ],
        windows: vec![
            BlueprintWindow {
                room: "B1".to_string(),
                side: CardinalSide::South,
                style: WindowStyle::StandardWindow,
            },
            BlueprintWindow {
                room: "B2".to_string(),
                side: CardinalSide::South,
                style: WindowStyle::StandardWindow,
            },
        ],
    };
    CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 10,
        grid_rows: 8,
        floors: vec![f1, f2],
        stairs: vec![BlueprintStair {
            from_floor_index: 1,
            to_floor_index: 2,
            rect: GridRect {
                x: 2,
                y: 4,
                w: 2,
                h: 2,
            },
            kind: StairKind::UShaped,
            entry_side_1f: CardinalSide::South,
            exit_side_2f: CardinalSide::South,
            turn_direction: StairTurnDirection::Clockwise,
            corner_style: StairCornerStyle::Winder3Per90,
        }],
        roof_kind: None,
        idempotency_key: "bp-vlm-1".to_string(),
        rationale: "テスト用 2 階建て住宅".to_string(),
    }
}

fn setup_empty_two_story_engine() -> PatchEngine {
    let mut doc = empty_project("vlm-review-test", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.site.road_edges = vec![RoadEdge {
        edge_index: 0,
        width: Mm(6_000),
        setback_required: false,
    }];
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: Vec::new(),
        walls: Vec::new(),
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: Vec::new(),
        fixtures: Vec::new(),
    });
    let mut engine = PatchEngine::new(doc);
    engine.set_validation_config(ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    });
    engine
}

fn build_sample_pending_proposal(engine: &PatchEngine) -> PendingProposal {
    let bp = build_valid_blueprint_args();
    let compiled = compile_floorplan_blueprint(engine, &bp, None, engine.validation_config())
        .expect("blueprint compile should succeed");
    PendingProposal {
        run_id: "run-vlm-1".to_string(),
        base_revision: engine.document().revision,
        batch: compiled.batch,
        rationale: "初期案".to_string(),
        report: compiled.report,
        designer_profile_id: Some("designer-prof".to_string()),
        baseline_score_total: None,
        source_blueprint: Some(bp),
        source_budget: None,
        source_zoning: None,
    }
}

#[test]
fn t_st_05_preview_png_is_deterministic_valid_and_has_1to1_legend() {
    let doc = sample_two_story_house();
    let b1 = render_floorplan_preview_bundle(&doc);
    let b2 = render_floorplan_preview_bundle(&doc);
    assert_eq!(b1.floors.len(), 2);
    assert_eq!(b1, b2, "PNG rendering must be fully deterministic");

    for floor_preview in &b1.floors {
        assert_eq!(floor_preview.width, PREVIEW_IMAGE_WIDTH);
        assert_eq!(floor_preview.height, PREVIEW_IMAGE_HEIGHT);
        let (w, h, rgb) = decode_rgb_png(&floor_preview.png_bytes).expect("valid PNG");
        assert_eq!(w, PREVIEW_IMAGE_WIDTH);
        assert_eq!(h, PREVIEW_IMAGE_HEIGHT);
        assert_eq!(rgb.len(), (w * h * 3) as usize);
        // 単色塗りつぶしではなく複数色（部屋・壁・文字）が描かれていること
        let unique_sample_colors: std::collections::HashSet<[u8; 3]> =
            rgb.as_chunks::<3>().0.iter().step_by(37).copied().collect();
        assert!(
            unique_sample_colors.len() >= 4,
            "floor {} should contain multiple rendered colors, got {}",
            floor_preview.floor_name,
            unique_sample_colors.len()
        );
    }

    let legend = build_floorplan_legend_text(&doc);
    assert!(legend.contains("PNG Image Legend (ASCII Code -> Room):"));
    for floor_preview in &b1.floors {
        for entry in &floor_preview.legend {
            assert!(
                legend.contains(&format!("{} = {}", entry.code, entry.room_name)),
                "legend missing entry {} = {}",
                entry.code,
                entry.room_name
            );
            assert!(
                entry.code.chars().all(|c| c.is_ascii_alphanumeric()),
                "PNG code must be ASCII-only: {}",
                entry.code
            );
        }
    }

    let attachments = b1.to_image_attachments();
    assert_eq!(attachments.len(), 2);
    assert_eq!(attachments[0].mime_type, "image/png");
    let decoded_b64 = base64::engine::general_purpose::STANDARD
        .decode(&attachments[0].data_base64)
        .expect("valid base64");
    assert_eq!(decoded_b64, b1.floors[0].png_bytes);
}

#[test]
fn t_st_05_room_codes_disambiguate_duplicate_kinds_deterministically() {
    let rect = |x: i64| {
        vec![
            Point2::new(x, 0),
            Point2::new(x + 2730, 0),
            Point2::new(x + 2730, 3640),
            Point2::new(x, 3640),
        ]
    };
    let make_room = |name: &str, kind: RoomKind, x: i64| Room {
        id: RoomId::new_v4(),
        name: name.to_string(),
        kind,
        polygon: rect(x),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let floor = Floor {
        id: FloorId::new_v4(),
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(2900),
        floor_height: Mm(2800),
        default_ceiling_height: Mm(2400),
        rooms: vec![
            make_room("主寝室", RoomKind::Bedroom, 0),
            make_room("子ども室", RoomKind::Bedroom, 2730),
            make_room("WIC", RoomKind::Storage, 5460),
            make_room("納戸", RoomKind::Storage, 8190),
            make_room("トイレ", RoomKind::Toilet, 10920),
        ],
        walls: Vec::new(),
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: Vec::new(),
        fixtures: Vec::new(),
    };
    let codes: Vec<String> = assign_floor_room_codes(&floor)
        .into_iter()
        .map(|(_, c)| c)
        .collect();
    assert_eq!(codes, vec!["BR1", "BR2", "CL1", "CL2", "WC"]);
}

#[test]
fn t_st_05_llm_request_deserializes_without_image_attachments() {
    let legacy_json = json!({
        "model_name": "gpt-5",
        "system_instruction": "sys",
        "user_prompt": "hi",
        "context_json": "{}",
        "feedback_diagnostics": null,
        "attempt": 0
    });
    let req: LlmRequest = serde_json::from_value(legacy_json).expect("backward compat deserialize");
    assert!(req.image_attachments.is_empty());
}

#[tokio::test]
async fn t_st_05_multimodal_wiremock_payloads_and_backward_compat() {
    let server = MockServer::start().await;
    let creds = Arc::new(InMemoryCredentialStore::default());
    let sr = creds.insert("k", "secret-val");
    let sample_att = ImageAttachment {
        mime_type: "image/png".to_string(),
        data_base64: "iVBORw0KGgo=".to_string(),
        label: Some("1F preview".to_string()),
    };
    let make_req = |atts: Vec<ImageAttachment>| LlmRequest {
        model_name: "test-model".to_string(),
        system_instruction: "sys".to_string(),
        user_prompt: "review".to_string(),
        context_json: "{}".to_string(),
        feedback_diagnostics: None,
        attempt: 0,
        conversation_history: Vec::new(),
        thinking_effort: ThinkingEffort::Low,
        tool_mode: AiToolMode::ReviewerReadOnly,
        allow_web_search_tool: false,
        allow_web_fetch_tool: false,
        enable_native_web_search: false,
        image_attachments: atts,
    };

    // 1. Gemini inlineData
    Mock::given(method("POST"))
        .and(path("/v1beta/models/test-model:generateContent"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "candidates": [{
                "content": { "parts": [{ "text": "ok" }] }
            }]
        })))
        .mount(&server)
        .await;
    let gemini =
        GeminiProvider::new("g", Some(server.uri()), Some(sr.clone()), 10, creds.clone()).unwrap();
    assert!(gemini.supports_image_attachments());
    gemini
        .generate(make_req(vec![sample_att.clone()]))
        .await
        .unwrap();

    // 2. Anthropic image/base64
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "content": [{ "type": "text", "text": "ok" }]
        })))
        .mount(&server)
        .await;
    let anthropic =
        AnthropicProvider::new("a", Some(server.uri()), Some(sr.clone()), 10, creds.clone())
            .unwrap();
    assert!(anthropic.supports_image_attachments());
    anthropic
        .generate(make_req(vec![sample_att.clone()]))
        .await
        .unwrap();

    // 3. OpenAI & OpenRouter image_url (and image-empty backward compat string content)
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "content": "ok" } }]
        })))
        .mount(&server)
        .await;
    let openai = OpenAiCompatibleProvider::openai(
        "o",
        Some(server.uri()),
        Some(sr.clone()),
        10,
        creds.clone(),
    )
    .unwrap();
    let openrouter = OpenAiCompatibleProvider::openrouter(
        "or",
        Some(server.uri()),
        Some(sr.clone()),
        10,
        creds.clone(),
    )
    .unwrap();
    let local =
        OpenAiCompatibleProvider::local("loc", server.uri(), None, 10, creds.clone()).unwrap();
    assert!(openai.supports_image_attachments());
    assert!(openrouter.supports_image_attachments());
    assert!(!local.supports_image_attachments());

    openai.generate(make_req(vec![sample_att])).await.unwrap();
    openai.generate(make_req(Vec::new())).await.unwrap();

    let received = server.received_requests().await.unwrap();
    let g_body: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(
        g_body["contents"][0]["parts"][2]["inlineData"]["mimeType"],
        "image/png"
    );
    assert_eq!(
        g_body["contents"][0]["parts"][2]["inlineData"]["data"],
        "iVBORw0KGgo="
    );

    let a_body: serde_json::Value = serde_json::from_slice(&received[1].body).unwrap();
    assert_eq!(a_body["messages"][0]["content"][2]["type"], "image");
    assert_eq!(
        a_body["messages"][0]["content"][2]["source"]["type"],
        "base64"
    );
    assert_eq!(
        a_body["messages"][0]["content"][2]["source"]["media_type"],
        "image/png"
    );

    let o_img_body: serde_json::Value = serde_json::from_slice(&received[2].body).unwrap();
    assert_eq!(o_img_body["messages"][1]["content"][2]["type"], "image_url");
    assert_eq!(
        o_img_body["messages"][1]["content"][2]["image_url"]["url"],
        "data:image/png;base64,iVBORw0KGgo="
    );

    let o_txt_body: serde_json::Value = serde_json::from_slice(&received[3].body).unwrap();
    assert!(
        o_txt_body["messages"][1]["content"].is_string(),
        "empty image_attachments must preserve string content format"
    );
}

#[tokio::test]
async fn t_st_05_manual_review_vlm_attach_non_vlm_skip_and_http400_fallback() {
    let engine = setup_empty_two_story_engine();
    let pending = build_sample_pending_proposal(&engine);
    let rev_input = DetachedReviewInput {
        session_id: "s1".to_string(),
        engine_snapshot: engine.clone(),
        pending_proposal: pending,
        designer_model_name: "designer".to_string(),
        reviewer_model_name: "reviewer".to_string(),
        thinking_effort: ThinkingEffort::Low,
        secrets: Vec::new(),
    };

    // (1) 画像対応プロバイダ -> 2 枚 PNG が添付されること
    let designer_idle = MockLlmProvider::new("designer", Vec::new());
    let reviewer_vlm = MockLlmProvider::new("rev-vlm", vec![Ok(approve_review_response())])
        .with_image_attachments(true);
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let out_vlm = execute_detached_review_with_activities(
        &rev_input,
        &designer_idle,
        &reviewer_vlm,
        rx,
        None,
    )
    .await;
    assert!(!out_vlm.cancelled);
    assert!(out_vlm.review_report.is_some());
    let reqs = reviewer_vlm.recorded_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].image_attachments.len(), 2);
    assert!(reqs[0].context_json.contains("PNG Image Legend"));
    assert!(out_vlm.activities.iter().any(|a| {
        a.kind == AiActivityKind::Review && a.summary.contains("VLM画像レビュー (PNG 2枚)")
    }));

    // (2) 画像非対応プロバイダ -> 添付なしで完走すること
    let reviewer_text = MockLlmProvider::new("rev-txt", vec![Ok(approve_review_response())]);
    let (_tx2, rx2) = tokio::sync::watch::channel(false);
    let out_txt = execute_detached_review_with_activities(
        &rev_input,
        &designer_idle,
        &reviewer_text,
        rx2,
        None,
    )
    .await;
    assert!(out_txt.review_report.is_some());
    assert!(
        reviewer_text.recorded_requests()[0]
            .image_attachments
            .is_empty()
    );

    // (3) 画像対応宣言プロバイダが HTTP 400 (image unsupported) -> 1回だけ画像を外して自動フォールバック
    let reviewer_400 = MockLlmProvider::new(
        "rev-400",
        vec![
            Err(AiProviderError::Other(
                "HTTP 400: image input is unsupported for this model".to_string(),
            )),
            Ok(approve_review_response()),
        ],
    )
    .with_image_attachments(true);
    let (_tx3, rx3) = tokio::sync::watch::channel(false);
    let out_fb = execute_detached_review_with_activities(
        &rev_input,
        &designer_idle,
        &reviewer_400,
        rx3,
        None,
    )
    .await;
    assert!(out_fb.review_report.is_some());
    let fb_reqs = reviewer_400.recorded_requests();
    assert_eq!(fb_reqs.len(), 2);
    assert_eq!(fb_reqs[0].image_attachments.len(), 2);
    assert!(fb_reqs[1].image_attachments.is_empty());
    assert!(out_fb.activities.iter().any(|a| {
        a.kind == AiActivityKind::Review && a.summary.contains("自動フォールバック")
    }));
}

#[tokio::test]
async fn t_st_05_auto_review_attaches_png_and_falls_back_on_http400() {
    let engine = setup_empty_two_story_engine();
    let bp = build_valid_blueprint_args();
    let budget_call = LlmToolCall {
        name: "calculate_area_budget".to_string(),
        arguments_json: json!({
            "target_floors": 2,
            "target_total_tsubo": 30.0,
            "subdivision": 1,
            "desired_rooms": [
                {"name": "LDK", "kind": "living", "desired_tatami": 18.0, "floor_index": 1},
                {"name": "主寝室", "kind": "bedroom", "desired_tatami": 8.0, "floor_index": 2}
            ]
        })
        .to_string(),
    };
    let zoning_call = LlmToolCall {
        name: "plan_architectural_zoning".to_string(),
        arguments_json: json!({
            "entrance_side": "south",
            "daylight_rooms_side": "south",
            "stair_region": "center",
            "wet_zone_region": "north_west",
            "floor_volumes": [
                {"floor_index": 1, "cols": 10, "rows": 8, "is_partial_upper_floor": false, "hallway_hub_connected_rooms": ["LDK", "玄関", "トイレ", "洗面"]},
                {"floor_index": 2, "cols": 10, "rows": 8, "is_partial_upper_floor": false, "hallway_hub_connected_rooms": ["主寝室", "子ども室", "WIC"]}
            ],
            "acoustic_buffer_strategy": "水回りを北西に集約",
            "rationale": "南側LDK"
        })
        .to_string(),
    };
    let bp_call = LlmToolCall {
        name: "compile_floorplan_blueprint".to_string(),
        arguments_json: serde_json::to_string(&bp).unwrap(),
    };
    let make_designer = || {
        MockLlmProvider::new(
            "designer",
            vec![
                Ok(LlmResponse {
                    raw_tool_json: String::new(),
                    raw_questions_json: None,
                    token_usage: TokenUsage::default(),
                    tool_calls: vec![budget_call.clone()],
                    assistant_message: None,
                    thinking_summary: None,
                    citations: Vec::new(),
                }),
                Ok(LlmResponse {
                    raw_tool_json: String::new(),
                    raw_questions_json: None,
                    token_usage: TokenUsage::default(),
                    tool_calls: vec![zoning_call.clone()],
                    assistant_message: None,
                    thinking_summary: None,
                    citations: Vec::new(),
                }),
                Ok(LlmResponse {
                    raw_tool_json: String::new(),
                    raw_questions_json: None,
                    token_usage: TokenUsage::default(),
                    tool_calls: vec![bp_call.clone()],
                    assistant_message: None,
                    thinking_summary: None,
                    citations: Vec::new(),
                }),
            ],
        )
    };
    let reviewer = Arc::new(
        MockLlmProvider::new(
            "auto-rev",
            vec![
                Err(AiProviderError::Other(
                    "HTTP 400: vision content unsupported".to_string(),
                )),
                Ok(approve_review_response()),
            ],
        )
        .with_image_attachments(true),
    );
    let input = DetachedAiInput {
        run_id: "auto-vlm-1".to_string(),
        base_revision: engine.document().revision,
        engine_snapshot: engine,
        model_name: "designer-m".to_string(),
        safe_prompt: "2階建て住宅を作成してください".to_string(),
        context_str: "{}".to_string(),
        secrets: Vec::new(),
        max_retries: 1,
        conversation_history: Vec::new(),
        thinking_effort: ThinkingEffort::Low,
        reviewer: Some(ReviewerConfig {
            provider: reviewer.clone(),
            model_name: "rev-m".to_string(),
            max_rounds: 1,
            secrets: Vec::new(),
        }),
        designer_profile_id: Some("d-prof".to_string()),
        selected_element_context: None,
        last_rejection_feedback: None,
        web_research: None,
    };

    let designer = make_designer();
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let (act_tx, _act_rx) = tokio::sync::mpsc::unbounded_channel();
    let outcome = execute_detached_ai_with_activities(&input, &designer, rx, act_tx).await;
    assert!(matches!(
        outcome.next_state,
        AiWorkflowState::WaitingForApproval(_)
    ));
    let rev_reqs = reviewer.recorded_requests();
    assert_eq!(rev_reqs.len(), 2);
    assert_eq!(rev_reqs[0].image_attachments.len(), 2);
    assert!(rev_reqs[1].image_attachments.is_empty());
    assert!(outcome.activities.iter().any(|a| {
        a.kind == AiActivityKind::Review && a.summary.contains("自動フォールバック")
    }));

    // build_reviewer_input_report が凡例テキストを含むことを確認
    let doc2 = sample_two_story_house();
    let rep2 = validate_document(&doc2, &ValidationConfig::default());
    let sc2 = score_floorplan_quality(&doc2, &rep2);
    let text = build_reviewer_input_report(&doc2, &rep2, &sc2);
    assert!(text.contains("PNG Image Legend (ASCII Code -> Room):"));
    // 未使用 warnings 回避のための最小パッチ利用確認
    let _ = PatchBatch {
        idempotency_key: "noop".to_string(),
        source: ChangeSource::Human,
        description: "noop".to_string(),
        operations: Vec::<PatchOp>::new(),
    };
}
