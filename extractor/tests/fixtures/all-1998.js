// Excerpts of modules/libpref/src/init/all.js at c4cc52826abd, then at e5fde0dcb654.
// Each excerpt is verbatim.


// SYNTAX HINTS:  dashes are delimiters.  Use underscores instead.
//  The first character after a period must be alphabetic.

config("timebomb.expiration_time",-1);
config("timebomb.warning_time",-1);
config("timebomb.relative_timebomb_secret_name","general.bproxy_cert_digest");
config("timebomb.relative_timebomb_days",-1);
config("timebomb.relative_timebomb_warning_days",-1);

pref("network.search.url","http://cgi.netscape.com/cgi-bin/url_search.cgi?search=");
pref("general.bproxy_cert_digest",0);

pref("general.startup.browser",             true);

pref("browser.wfe.use_windows_colors",true);
pref("browser.startup_mode",1);
localDefPref("browser.bookmark_location",       "");
localDefPref("browser.addressbook_location",    "");
localDefPref("browser.socksfile_location",      "");
localDefPref("browser.ldapfile_location",       "");
