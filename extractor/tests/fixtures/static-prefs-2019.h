// Excerpts of modules/libpref/init/StaticPrefList.h at 1dd2bf7c63958863696630b60ae431998441d74c (parent of the commit that adds the yaml).
// Each excerpt is verbatim.

#ifdef RELEASE_OR_BETA
# define NOT_IN_RELEASE_OR_BETA_VALUE false
#else
# define NOT_IN_RELEASE_OR_BETA_VALUE true
#endif

#ifdef MOZ_WIDGET_GTK
VARCACHE_PREF(
  Live,
  "apz.gtk.kinetic_scroll.enabled",
   apz_gtk_kinetic_scroll_enabled,
  RelaxedAtomicBool, true
)
#endif

#if !defined(MOZ_WIDGET_ANDROID)
# define PREF_VALUE true
#else
# define PREF_VALUE false
#endif
VARCACHE_PREF(
  Once,
  "apz.keyboard.enabled",
   apz_keyboard_enabled,
  bool, PREF_VALUE
)
#undef PREF_VALUE


PREF("browser.active_color", String, "")
PREF("browser.anchor_color", String, "")

// Disable sending console to logcat on release builds.
VARCACHE_PREF(
  Live,
  "consoleservice.logcat",
   consoleservice_logcat,
  RelaxedAtomicBool, NOT_IN_RELEASE_OR_BETA_VALUE
)

#if !defined(ANDROID) && !defined(XP_MACOSX) && defined(XP_UNIX)
# define PREF_VALUE true
#else
# define PREF_VALUE false
#endif
VARCACHE_PREF(
  Live,
  "clipboard.autocopy",
  clipboard_autocopy,
  bool, PREF_VALUE
)
#undef PREF_VALUE

