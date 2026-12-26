package dev.gnomcode.app;

import static org.junit.Assert.assertEquals;

import java.time.LocalDate;
import java.time.ZonedDateTime;
import java.util.Locale;
import org.junit.Test;

public class WidgetDataTest {
    /** 26 December 2026 is a Saturday. */
    private static String label(String at, Locale locale) {
        return WidgetData.dayLabel(ZonedDateTime.parse(at), LocalDate.of(2026, 12, 26), locale);
    }

    @Test
    public void aDayInAnotherCalendarWeekHasItsDate() {
        assertEquals("Sun 18:00", label("2026-12-27T18:00:00+05:00", Locale.UK));
        // Two days away, but next week.
        assertEquals("Mon 28 Dec 18:00", label("2026-12-28T18:00:00+05:00", Locale.UK));
        assertEquals("Sat 2 Jan 13:01", label("2027-01-02T13:01:00+05:00", Locale.UK));
        // Six days ago is this week too, and the same weekday a year on is not.
        assertEquals("Mon 09:00", label("2026-12-21T09:00:00+05:00", Locale.UK));
        assertEquals("Mon 27 Dec 09:00", label("2027-12-27T09:00:00+05:00", Locale.UK));
    }

    @Test
    public void theWeekStartsWhereThePhoneSaysSo() {
        assertEquals("Sun 27 Dec 18:00", label("2026-12-27T18:00:00+05:00", Locale.US));
    }
}
