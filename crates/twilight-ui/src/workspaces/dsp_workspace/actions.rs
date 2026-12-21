use super::*;


#[derive(Debug, Clone, PartialEq)]
pub enum DspSceneOp {
    Create,
    Duplicate(String),
    Delete(String),
    ToggleEnabled(String, bool),
    Pin(Option<String>),
    SetRules(String, DspSceneRuleSummary),
    SetPriority(String, i32),
    SetInspectorTab(DspRackInspectorTab),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DspLibraryOp {
    ImportIr,
    ImportCorrection,
    ImportVst3Asset(String),
    RemoveAsset(String),
    BindAsset(String, String),
    SetFilter(String),
    SetQuery(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DspVst3Op {
    ToggleEnabled(bool),
    AddRoot,
    RemoveRoot(String),
    Unquarantine(String),
    SetPluginEnabled(String, bool),
    AssignStateAsset(String, Option<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspTedspOp {
    Export,
    Import,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DspAuditionOp {
    SetStartSeconds(f64),
    SetDurationSeconds(f64),
    MeasureAndMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspOverviewOp {
    ToggleFft(bool),
    SetFftSize(usize),
    TogglePeakHold(bool),
    TogglePause(bool),
    ToggleQuickTuning,
    ToggleDiagnostics,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqResponseView {
    #[default]
    Dsp,
    Headphone,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DspEqOp {
    ToggleAutoPreamp(bool),
    SavePreset(String),
    RenamePreset(String,String),
    DeletePreset(String),
    UpdatePreset(String,String),
    RestoreBuiltinPresets,
    ToggleOpra, ToggleOpraSearch, RefreshOpra, DisableOpra,
    ImportAutoEqCsv,
    ClearAutoEqCsv,
    SetResponseView(EqResponseView),
    ApplySnapshot(f64, Vec<EqBandModel>),
    EditBands(Vec<(usize, EqBandModel)>),
    AddBandAt(f64, f64),
    RemoveBands(Vec<usize>),
    AddBand,
    RemoveBand(usize),
}

/// Callback table decoupling [`AudioWorkspaceView`] from host state ownership.
#[derive(Clone, Default)]
pub struct DspWorkspaceActions {
    pub on_select_tab: Option<Rc<dyn Fn(AudioWorkspaceTab, &mut Window, &mut App)>>,
    pub on_toggle_dsp: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_select_scene: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_select_node: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_toggle_node: Option<Rc<dyn Fn(String, bool, &mut Window, &mut App)>>,
    pub on_move_node: Option<Rc<dyn Fn(usize, usize, &mut Window, &mut App)>>,
    pub on_add_node: Option<Rc<dyn Fn(DspNodeKind, &mut Window, &mut App)>>,
    pub on_remove_node: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_import_convolver_ir: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_update_convolver: Option<Rc<dyn Fn(String, ConvolverStateView, &mut Window, &mut App)>>,
    pub on_update_stereo: Option<Rc<dyn Fn(String, StereoFieldView, &mut Window, &mut App)>>,
    pub on_scan_vst3: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_assign_vst3: Option<Rc<dyn Fn(String, String, &mut Window, &mut App)>>,
    pub on_set_vst3_param: Option<Rc<dyn Fn(String, u32, f64, &mut Window, &mut App)>>,
    pub on_set_vst3_page: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_open_vst3_editor: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_close_vst3_editor: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_update_output_stage: Option<Rc<dyn Fn(DspOutputStageModel, &mut Window, &mut App)>>,
    pub on_toggle_eq: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_set_eq_mode: Option<Rc<dyn Fn(EqMode, &mut Window, &mut App)>>,
    pub on_set_eq_band_count: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_set_eq_preamp: Option<Rc<dyn Fn(f64, &mut Window, &mut App)>>,
    pub on_select_eq_band: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_update_eq_band: Option<Rc<dyn Fn(usize, EqBandModel, &mut Window, &mut App)>>,
    pub on_apply_eq_preset: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_eq_op: Option<Rc<dyn Fn(DspEqOp, &mut Window, &mut App)>>,
    pub on_search_opra: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_apply_opra: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_toggle_audition: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_switch_audition_branch: Option<Rc<dyn Fn(AuditionBranchView, &mut Window, &mut App)>>,
    pub on_toggle_dropdown: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
    pub on_undo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_redo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_number_param: Option<Rc<dyn Fn(String, String, f64, &mut Window, &mut App)>>,
    pub on_revert: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_apply: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_node_param: Option<Rc<dyn Fn(String, String, serde_json::Value, &mut Window, &mut App)>>,
    pub on_reset_node_params: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_scene_op: Option<Rc<dyn Fn(DspSceneOp, &mut Window, &mut App)>>,
    pub on_library_op: Option<Rc<dyn Fn(DspLibraryOp, &mut Window, &mut App)>>,
    pub on_vst3_op: Option<Rc<dyn Fn(DspVst3Op, &mut Window, &mut App)>>,
    pub on_tedsp_op: Option<Rc<dyn Fn(DspTedspOp, &mut Window, &mut App)>>,
    pub on_audition_op: Option<Rc<dyn Fn(DspAuditionOp, &mut Window, &mut App)>>,
    pub on_overview_op: Option<Rc<dyn Fn(DspOverviewOp, &mut Window, &mut App)>>,
    pub on_set_buffer_draft: Option<Rc<dyn Fn(u32, &mut Window, &mut App)>>,
    pub on_apply_buffer: Option<Rc<dyn Fn(u32, &mut Window, &mut App)>>,
    pub on_open_detached: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_focus_detached: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_dock_detached: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}
