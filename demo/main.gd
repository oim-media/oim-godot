extends Control

const ARTWORKS := {
	"windmill": {
		"title": "Windmill Skies (Game Capsule)",
		"path": "res://assets/windmill_skies.oim",
	},
	"meadow": {
		"title": "Meadow Chronicles (Title Screen)",
		"path": "res://assets/meadow_chronicles.oim",
	},
	"banner": {
		"title": "OIM for Godot 4",
		"path": "res://assets/godot_banner.oim",
	},
	"sword": {
		"title": "Aether Blade (RPG Card)",
		"path": "res://assets/aether_blade.oim",
	},
}

const PALETTES := ["", "dark", "light"]

@onready var oim_view: OimTextureRect = %OimView
@onready var btn_windmill: Button = %BtnWindmill
@onready var btn_meadow: Button = %BtnMeadow
@onready var btn_banner: Button = %BtnBanner
@onready var btn_sword: Button = %BtnSword
@onready var lang_box: HBoxContainer = %LangBox
@onready var palette_option: OptionButton = %PaletteOption
@onready var btn_play_pause: Button = %BtnPlayPause
@onready var status_label: Label = %StatusLabel

var current_key := "windmill"
var lang_buttons: Dictionary = {}
var status_accum := 0.0
var last_clicked_slot := ""

func _ready() -> void:
	palette_option.add_item("Default", 0)
	palette_option.add_item("Dark", 1)
	palette_option.add_item("Light", 2)
	palette_option.item_selected.connect(_on_palette_selected)

	btn_windmill.pressed.connect(func(): _load_artwork("windmill"))
	btn_meadow.pressed.connect(func(): _load_artwork("meadow"))
	btn_banner.pressed.connect(func(): _load_artwork("banner"))
	btn_sword.pressed.connect(func(): _load_artwork("sword"))
	btn_play_pause.pressed.connect(_on_toggle_play)

	oim_view.slot_clicked.connect(_on_slot_clicked)
	oim_view.language_changed.connect(func(_lang): _update_status())

	_load_artwork("windmill")

	var user_args := OS.get_cmdline_user_args()
	if "--capture-screenshots" in user_args:
		_capture_screenshots()
	elif "--capture-gif-frames" in user_args:
		_capture_gif_frames()

func _capture_screenshots() -> void:
	var out_dir := ProjectSettings.globalize_path("res://../docs/screenshots")
	DirAccess.make_dir_recursive_absolute(out_dir)
	get_window().size = Vector2i(1280, 720)

	# 1. Windmill Skies 16:9 Game Capsule (EN)
	_load_artwork("windmill")
	_on_select_lang("en")
	while oim_view.get_last_render_ms() <= 0.0:
		await get_tree().process_frame
	await get_tree().create_timer(0.45).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("01-windmill-skies-en.png"))

	# 2. Windmill Skies 16:9 Game Capsule (ES)
	_on_select_lang("es")
	await get_tree().create_timer(0.5).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("02-windmill-skies-es.png"))

	# 3. Windmill Skies 16:9 Game Capsule (JA)
	_on_select_lang("ja")
	await get_tree().create_timer(0.5).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("03-windmill-skies-ja.png"))

	# 4. Meadow Chronicles (EN)
	_load_artwork("meadow")
	_on_select_lang("en")
	await get_tree().create_timer(0.6).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("04-meadow-chronicles-en.png"))

	# 5. Godot 4 Banner (ES, Light)
	_load_artwork("banner")
	_on_select_lang("es")
	palette_option.select(2)
	_on_palette_selected(2)
	await get_tree().create_timer(0.45).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("05-godot-banner-es-light.png"))

	get_tree().quit()

func _capture_gif_frames() -> void:
	var out_dir := ProjectSettings.globalize_path("res://../docs/gif_frames")
	DirAccess.make_dir_recursive_absolute(out_dir)
	get_window().size = Vector2i(960, 540)

	var frame_idx := 0
	var steps := [
		["windmill", "en", 0, 14],
		["windmill", "es", 0, 14],
		["windmill", "ja", 0, 14],
		["meadow", "en", 0, 14],
		["meadow", "ja", 0, 14],
		["banner", "en", 1, 14],
		["banner", "es", 2, 14],
	]
	for step in steps:
		if current_key != step[0]:
			_load_artwork(step[0])
		_on_select_lang(step[1])
		palette_option.select(step[2])
		_on_palette_selected(step[2])
		while oim_view.get_last_render_ms() <= 0.0:
			await get_tree().process_frame
		await get_tree().create_timer(0.45).timeout
		for i in range(step[3]):
			_update_status()
			await RenderingServer.frame_post_draw
			var fname := "frame_%03d.png" % frame_idx
			get_viewport().get_texture().get_image().save_png(out_dir.path_join(fname))
			frame_idx += 1
			await get_tree().create_timer(0.08).timeout

	get_tree().quit()

func _process(delta: float) -> void:
	status_accum += delta
	if status_accum >= 0.15:
		status_accum = 0.0
		_update_status()

func _load_artwork(key: String) -> void:
	current_key = key
	btn_windmill.button_pressed = (key == "windmill")
	btn_meadow.button_pressed = (key == "meadow")
	btn_banner.button_pressed = (key == "banner")
	btn_sword.button_pressed = (key == "sword")

	var info: Dictionary = ARTWORKS[key]
	var ok := oim_view.load_from_file(info["path"])
	if not ok:
		status_label.text = "Failed to load: " + info["path"]
		return

	_rebuild_language_buttons()
	_sync_play_button()
	_update_status()

func _rebuild_language_buttons() -> void:
	for child in lang_box.get_children():
		child.queue_free()
	lang_buttons.clear()

	var langs := oim_view.get_languages()
	var active_lang := oim_view.get_language()
	for code in langs:
		var b := Button.new()
		b.text = code.to_upper()
		b.toggle_mode = true
		b.button_pressed = (code == active_lang)
		b.pressed.connect(func(): _on_select_lang(code))
		lang_box.add_child(b)
		lang_buttons[code] = b

func _on_select_lang(code: String) -> void:
	oim_view.set_language(code)
	for k in lang_buttons.keys():
		lang_buttons[k].button_pressed = (k == oim_view.get_language())
	_update_status()

func _on_palette_selected(idx: int) -> void:
	oim_view.set_palette(PALETTES[idx])
	_update_status()

func _on_toggle_play() -> void:
	if oim_view.is_playing():
		oim_view.pause()
	else:
		oim_view.play()
	_sync_play_button()
	_update_status()

func _sync_play_button() -> void:
	var has_anim := oim_view.has_animations()
	btn_play_pause.disabled = not has_anim
	if not has_anim:
		btn_play_pause.text = "Static"
	elif oim_view.is_playing():
		btn_play_pause.text = "Pause"
	else:
		btn_play_pause.text = "Play"

func _on_slot_clicked(slot_id: String) -> void:
	last_clicked_slot = slot_id
	_update_status()

func _update_status() -> void:
	var info: Dictionary = ARTWORKS[current_key]
	var sz := oim_view.get_canvas_size()
	var pal := oim_view.get_palette()
	if pal.is_empty():
		pal = "default"
	var ms := oim_view.get_last_render_ms()
	var state := "Playing" if oim_view.is_playing() else ("Paused" if oim_view.has_animations() else "Static")
	var click_info := (" · Clicked: " + last_clicked_slot) if not last_clicked_slot.is_empty() else ""
	status_label.text = "%s · %dx%d · Lang: %s · Palette: %s · %s · %.1f ms (async thread) · 0 WebView%s" % [
		info["title"],
		sz.x,
		sz.y,
		oim_view.get_language().to_upper(),
		pal,
		state,
		ms,
		click_info,
	]
