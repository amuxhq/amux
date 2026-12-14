package sh.amux.shell

import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.features.CodeSize

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class KeptCodeSizeTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun theSizeAPinchEndsOnIsThereAtTheNextLaunch() {
        var launch by mutableStateOf(0)
        lateinit var size: CodeSize
        composeRule.setContent { key(launch) { size = rememberKeptCodeSize() } }
        composeRule.runOnIdle {
            assertEquals(CodeSize.DEFAULT, size.sp)
            size.set(17.4f)
            size.settle()
            size.set(20f)
        }
        launch = 1
        composeRule.runOnIdle { assertEquals("a pinch not ended keeps nothing", 17.5f, size.sp) }
    }
}
