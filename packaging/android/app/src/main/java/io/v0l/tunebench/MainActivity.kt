package io.v0l.tunebench

import android.os.Bundle
import android.util.Log
import android.view.WindowManager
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
        LuminaVideo.init(this)
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
}
