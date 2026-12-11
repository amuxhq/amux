package sh.amux.words

import org.junit.Assert.assertEquals
import org.junit.Test

class PlaceNamesTest {
    @Test
    fun theLocalSuffixIsDropped() {
        assertEquals("Adas-MacBook-Pro", PlaceNames.host("Adas-MacBook-Pro.local"))
        assertEquals("studio", PlaceNames.host("studio.LOCAL"))
        assertEquals("studio", PlaceNames.host("studio"))
        assertEquals(".local", PlaceNames.host(".local"))
    }

    @Test
    fun aPathReadWholeWritesOnlyItsHomeAsATilde() {
        assertEquals("~/source/amux", PlaceNames.path("/Users/ada/source/amux"))
        assertEquals("~/work/api", PlaceNames.path("/home/ada/work/api"))
        assertEquals("~", PlaceNames.path("/Users/ada"))
        assertEquals("/Users/Shared/tally", PlaceNames.path("/Users/Shared/tally"))
        assertEquals("/opt/build/amux", PlaceNames.path("/opt/build/amux"))
    }
}
