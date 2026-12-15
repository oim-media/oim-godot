extends Control

const ARTWORKS := {
	"marea": {
		"title": "Red Sail",
		"path": "res://assets/marea_baja.oim",
	},
	"mark": {
		"title": "Mark Card",
		"path": "res://assets/mark_card.oim",
	},
}

const PALETTES := ["", "dark", "light"]

@onready var oim_view: OimTextureRect = %OimView
@onready var btn_marea: Button = %BtnMarea
@onready var btn_mark: Button = %BtnMark
@onready var lang_box: HBoxContainer = %LangBox
@onready var palette_option: OptionButton = %PaletteOption
@onready var btn_play_pause: Button = %BtnPlayPause
@onready var status_label: Label = %StatusLabel

var current_key := "marea"
var lang_buttons: Dictionary = {}
var status_accum := 0.0

func _ready() -> void:
	palette_option.add_item("Default", 0)
	palette_option.add_item("Dark", 1)
	palette_option.add_item("Light", 2)
	palette_option.item_selected.connect(_on_palette_selected)

	btn_marea.pressed.connect(func(): _load_artwork("marea"))
	btn_mark.pressed.connect(func(): _load_artwork("mark"))
	btn_play_pause.pressed.connect(_on_toggle_play)

	_load_artwork("marea")

	if "--capture-screenshots" in OS.get_cmdline_user_args():
		_capture_screenshots()

func _capture_screenshots() -> void:
	var out_dir := ProjectSettings.globalize_path("res://../docs/screenshots")
	DirAccess.make_dir_recursive_absolute(out_dir)
	get_window().size = Vector2i(1280, 720)

	# 1. Red Sail (ES)
	_load_artwork("marea")
	_on_select_lang("es")
	await get_tree().create_timer(0.6).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("01-red-sail-es.png"))

	# 2. Red Sail (EN)
	_on_select_lang("en")
	await get_tree().create_timer(0.5).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("02-red-sail-en.png"))

	# 3. Mark Card
	_load_artwork("mark")
	_on_select_lang("en")
	await get_tree().create_timer(0.3).timeout
	_update_status()
	await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png(out_dir.path_join("03-mark-card.png"))

	get_tree().quit()

func _process(delta: float) -> void:
	status_accum += delta
	if status_accum >= 0.15:
		status_accum = 0.0
		_update_status()

func _load_artwork(key: String) -> void:
	current_key = key
	btn_marea.button_pressed = (key == "marea")
	btn_mark.button_pressed = (key == "mark")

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

func _update_status() -> void:
	var info: Dictionary = ARTWORKS[current_key]
	var sz := oim_view.get_canvas_size()
	var pal := oim_view.get_palette()
	if pal.is_empty():
		pal = "default"
	var ms := oim_view.get_last_render_ms()
	var state := "Playing" if oim_view.is_playing() else ("Paused" if oim_view.has_animations() else "Static")
	status_label.text = "%s · %dx%d · Lang: %s · Palette: %s · %s · %.1f ms/frame · 0 WebView (Rust GDExtension)" % [
		info["title"],
		sz.x,
		sz.y,
		oim_view.get_language().to_upper(),
		pal,
		state,
		ms,
	]
