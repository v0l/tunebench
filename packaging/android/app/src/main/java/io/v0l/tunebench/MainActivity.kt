package io.v0l.tunebench

import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.WindowManager
import androidx.core.view.WindowCompat
import com.google.androidgamesdk.GameActivity
import com.luminavideo.bridge.LuminaVideo

class MainActivity : GameActivity() {
    companion object {
        private const val TAG = "tunebench"

        init {
            try {
                System.loadLibrary("tunebench")
                Log.i(TAG, "Loaded libtunebench.so")
            } catch (e: UnsatisfiedLinkError) {
                Log.e(TAG, "Failed to load libtunebench.so: ${e.message}")
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        LuminaVideo.nativeLibrary = "tunebench"
        LuminaVideo.init(this)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        if (Build.VERSION.SDK_INT >= 28) {
            window.attributes.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
}
