package dev.kolen.panda

import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

// What Back closes before it leaves the page, as it does elsewhere: a dialog
// (as Escape would), else a drawer, by a click beside it (ui/src/layout.ts).
// True when there was one.
private const val CLOSE = """(() => {
  const dialog = [...document.querySelectorAll('dialog[open]')].pop();
  if (dialog) {
    if (dialog.dispatchEvent(new Event('cancel', { cancelable: true }))) dialog.close();
    return true;
  }
  const scrim = document.getElementById('scrim');
  if (scrim && !scrim.hidden) {
    scrim.click();
    return true;
  }
  return false;
})()"""

// In place of the generated project's (scripts/android-project). The web
// view is kept clear of the system bars, a camera's cutout and the
// keyboard: Android's web view does not tell the page of them all.
class MainActivity : TauriActivity() {
  override fun onWebViewCreate(webView: WebView) {
    // (posted, to be added after Tauri's own callbacks, and so asked first)
    webView.post {
      onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          webView.evaluateJavascript(CLOSE) { closed ->
            if (closed != "true") {
              if (webView.canGoBack()) webView.goBack() else moveTaskToBack(true)
            }
          }
        }
      })
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // (behind the bars: the page's ground, ink or paper by the system)
    window.decorView.setBackgroundColor(getColor(R.color.panda_ground))
    ViewCompat.setOnApplyWindowInsetsListener(findViewById(android.R.id.content)) { view, insets ->
      val kept = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(kept.left, kept.top, kept.right, kept.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }
}
