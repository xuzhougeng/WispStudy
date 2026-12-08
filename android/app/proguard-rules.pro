# The answer's page calls these through addJavascriptInterface.
-keepclassmembers class com.wisp.study.android.ui.AnswerBridge {
    @android.webkit.JavascriptInterface <methods>;
}
