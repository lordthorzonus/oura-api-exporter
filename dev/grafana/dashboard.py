"""Generates the Grafana dashboard.

Usage: python3 -I dev/grafana/dashboard.py dev/grafana/provisioning/dashboards/oura.json

The queries use MetricsQL (`timezone_offset`), so the datasource must be VictoriaMetrics.
"""
import json
import sys

DS = {"type": "prometheus", "uid": "${datasource}"}
P = 'person="$person"'
NIGHT = 'person="$person",type="long_sleep"'

RED, ORANGE, YELLOW, GREEN, DARK_GREEN = "#F2495C", "#FF9830", "#FADE2A", "#73BF69", "#37872D"
# Heart rate is a measurement, not a warning, so it gets a softer colour than RED.
HEART = "#FF7383"
BLUE, LIGHT_BLUE, DARK_BLUE, PURPLE, GREY = "#5794F2", "#8AB8FF", "#1F60C4", "#B877D9", "#8E8E8E"

# Oura's own bands: below 70 pays attention, 85 and up is optimal.
SCORE_STEPS = [(None, RED), (60, ORANGE), (70, GREEN), (85, DARK_GREEN)]
STAGES = {"deep": DARK_BLUE, "REM": "#2CC6B4", "light": LIGHT_BLUE, "awake": ORANGE}


# --- queries ---------------------------------------------------------------------------

def daily(metric, labels=P):
    """Daily values have one sample per day, so read the last one in each 1d step."""
    return f"last_over_time({metric}{{{labels}}}[1d])"


def weekly(metric, labels=P):
    """The average of the last seven daily samples."""
    return f"avg_over_time({metric}{{{labels}}}[7d])"


def clock(timestamp):
    """Local time of day as hours from midnight, from -6 (18:00) to 18 (next day 18:00), so
    23:30 is -0.5 and a late wake-up at 13:00 is 13."""
    return f'((({timestamp}) + timezone_offset("$timezone") + 21600) % 86400 - 21600) / 3600'


def clock_names():
    """Shows hours from midnight as the clock time, rounded to the minute: -0.5 as "23:30".
    Grafana has no time-of-day unit, and a time unit on the axis gives ticks such as 21:53, so
    the values stay hours, with whole-hour ticks, and these mappings name them."""
    mappings = []
    for minute in range(-6 * 60, 18 * 60):
        mappings.append({"type": "range", "options": {
            "from": round((minute - 0.5) / 60, 4), "to": round((minute + 0.5) / 60, 4),
            "result": {"text": f"{minute // 60 % 24:02d}:{minute % 60:02d}"},
        }})
    return mappings


def q(expr, legend="", ref="A"):
    return {"datasource": DS, "expr": expr, "legendFormat": legend, "refId": ref}


def queries(*pairs):
    return [q(expr, legend, chr(ord("A") + index)) for index, (expr, legend) in enumerate(pairs)]


# --- field config ----------------------------------------------------------------------

def steps(pairs):
    return {"mode": "absolute", "steps": [{"value": value, "color": color} for value, color in pairs]}


def fixed(color):
    return {"mode": "fixed", "fixedColor": color}


def override(name, **properties):
    renamed = {"displayName" if key == "display" else key.replace("__", "."): value
               for key, value in properties.items()}
    return {
        "matcher": {"id": "byName", "options": name},
        "properties": [{"id": key, "value": value} for key, value in renamed.items()],
    }


def colors(mapping):
    return [override(name, color=fixed(color)) for name, color in mapping.items()]


def labels_to_names(names):
    """Shows `hrv_balance` as "HRV balance"."""
    return [override(name, display=label) for name, label in names.items()]


def value_names(pairs):
    """Value mappings for codes such as sleep stages: (value, text, color)."""
    return [{"type": "value", "options": {
        str(value): {"text": text, "color": color, "index": index}
        for index, (value, text, color) in enumerate(pairs)
    }}]


LINE = {"drawStyle": "line", "lineWidth": 2, "fillOpacity": 10, "gradientMode": "opacity",
        "lineInterpolation": "smooth", "showPoints": "never", "spanNulls": 3 * 86400 * 1000}
THIN = {**LINE, "lineWidth": 1, "fillOpacity": 0, "showPoints": "always", "pointSize": 3}
DASHED = {**LINE, "fillOpacity": 0, "lineStyle": {"fill": "dash", "dash": [6, 4]}}
BARS = {"drawStyle": "bars", "lineWidth": 0, "fillOpacity": 85, "gradientMode": "none",
        "showPoints": "never", "barAlignment": 0}
STACKED = {**BARS, "stacking": {"mode": "normal", "group": "A"}}
POINTS = {"drawStyle": "points", "pointSize": 3, "showPoints": "always", "fillOpacity": 0}


# --- panels ----------------------------------------------------------------------------

next_id = iter(range(1, 1000))


def base(kind, title, targets, grid, *, description=None, interval=None, time_from=None):
    panel = {"id": next(next_id), "type": kind, "title": title, "datasource": DS,
             "gridPos": dict(zip("xywh", grid)), "targets": targets}
    if description:
        panel["description"] = description
    if interval:
        panel["interval"] = interval
    if time_from:
        panel["timeFrom"] = time_from
        panel["hideTimeOverride"] = kind == "stat"
    return panel


def timeseries(title, targets, grid, *, style=LINE, unit=None, color=None, min=None, max=None,
               soft_min=None, decimals=None, overrides=(), legend_calcs=(), axis_label=None,
               thresholds=None, threshold_style=None, mappings=None, **rest):
    defaults = {"custom": {**style, "axisSoftMin": soft_min, "axisLabel": axis_label or ""},
                "color": color or {"mode": "palette-classic"}}
    for key, value in {"unit": unit, "min": min, "max": max, "decimals": decimals,
                       "mappings": mappings}.items():
        if value is not None:
            defaults[key] = value
    if thresholds:
        defaults["thresholds"] = steps(thresholds)
    if threshold_style:
        defaults["custom"]["thresholdsStyle"] = {"mode": threshold_style}
    panel = base("timeseries", title, targets, grid, **rest)
    panel["fieldConfig"] = {"defaults": defaults, "overrides": list(overrides)}
    panel["options"] = {
        "legend": {"showLegend": True, "displayMode": "list", "placement": "bottom",
                   "calcs": list(legend_calcs)},
        "tooltip": {"mode": "multi", "sort": "none"},
    }
    return panel


def stat(title, expr, grid, *, unit=None, thresholds=None, color=None, decimals=None,
         mappings=None, sparkline=True, **rest):
    panel = base("stat", title, [q(expr)], grid, **rest)
    defaults = {"color": color or {"mode": "thresholds"},
                "thresholds": steps(thresholds or [(None, BLUE)])}
    for key, value in {"unit": unit, "decimals": decimals, "mappings": mappings}.items():
        if value is not None:
            defaults[key] = value
    panel["fieldConfig"] = {"defaults": defaults, "overrides": []}
    panel["options"] = {
        "reduceOptions": {"calcs": ["lastNotNull"], "fields": "", "values": False},
        "colorMode": "value", "graphMode": "area" if sparkline else "none",
        "textMode": "value", "justifyMode": "center", "wideLayout": True,
    }
    return panel


def status_history(title, targets, grid, *, names, scale=(40, 100), **rest):
    """`scale` is the range from red to green."""
    panel = base("status-history", title, targets, grid, interval="1d", **rest)
    panel["fieldConfig"] = {
        "defaults": {"color": {"mode": "continuous-RdYlGr"}, "min": scale[0], "max": scale[1],
                     "custom": {"fillOpacity": 85, "lineWidth": 1}},
        "overrides": labels_to_names(names),
    }
    panel["options"] = {"showValue": "never", "rowHeight": 0.85, "colWidth": 0.9,
                        "legend": {"showLegend": False}, "tooltip": {"mode": "single"}}
    return panel


def state_timeline(title, targets, grid, *, mappings, show_values="auto", **rest):
    """Colours come from the value mappings. A `thresholds` colour mode would override them, and
    the legend cannot list mappings, so the state names are written in the blocks, or shown with
    `legend` when blocks are too short for them."""
    panel = base("state-timeline", title, targets, grid, **rest)
    panel["fieldConfig"] = {
        "defaults": {"mappings": mappings, "custom": {"fillOpacity": 85, "lineWidth": 0}},
        "overrides": [],
    }
    panel["options"] = {"showValue": show_values, "mergeValues": True, "rowHeight": 0.85,
                        "alignValue": "center", "legend": {"showLegend": False},
                        "tooltip": {"mode": "single"}}
    return panel


def legend(entries, grid):
    """A colour key as a borderless text panel, for state timelines."""
    chips = "".join(
        f'<span style="display:inline-block;width:12px;height:12px;border-radius:3px;'
        f'background:{color};margin:0 6px 0 16px;vertical-align:-1px"></span>{text}'
        for text, color in entries
    )
    return {"id": next(next_id), "type": "text", "title": "", "transparent": True,
            "gridPos": dict(zip("xywh", grid)),
            "options": {"mode": "html", "content": f'<div style="font-size:13px">{chips}</div>'}}


def row(title, y):
    return {"id": next(next_id), "type": "row", "title": title, "collapsed": False,
            "gridPos": {"x": 0, "y": y, "w": 24, "h": 1}, "panels": []}


# --- the dashboard ---------------------------------------------------------------------

READINESS = {"activity_balance": "Activity balance", "body_temperature": "Body temperature",
             "hrv_balance": "HRV balance", "previous_day_activity": "Previous day activity",
             "previous_night": "Previous night", "recovery_index": "Recovery index",
             "resting_heart_rate": "Resting heart rate", "sleep_balance": "Sleep balance",
             "sleep_regularity": "Sleep regularity"}
SLEEP = {"total_sleep": "Total sleep", "efficiency": "Efficiency", "restfulness": "Restfulness",
         "rem_sleep": "REM sleep", "deep_sleep": "Deep sleep", "latency": "Latency",
         "timing": "Timing"}
ACTIVITY = {"stay_active": "Stay active", "move_every_hour": "Move every hour",
            "meet_daily_targets": "Meet daily targets", "training_frequency": "Training frequency",
            "training_volume": "Training volume", "recovery_time": "Recovery time"}
RESILIENCE = {"sleep_recovery": "Sleep recovery", "daytime_recovery": "Daytime recovery",
              "stress": "Stress"}

SLEEP_STAGE_NAMES = value_names([(1, "Deep", STAGES["deep"]), (2, "Light", STAGES["light"]),
                                 (3, "REM", STAGES["REM"]), (4, "Awake", STAGES["awake"])])
ACTIVITY_LEVEL_NAMES = value_names([(0, "Not worn", "transparent"), (1, "Rest", BLUE),
                                    (2, "Inactive", GREY), (3, "Low", YELLOW),
                                    (4, "Medium", ORANGE), (5, "High", RED)])
STRESS_NAMES = value_names([(1, "Restored", GREEN), (2, "Normal", BLUE), (3, "Stressful", ORANGE)])
RESILIENCE_NAMES = value_names([(1, "Limited", RED), (2, "Adequate", ORANGE), (3, "Solid", YELLOW),
                                (4, "Strong", GREEN), (5, "Exceptional", DARK_GREEN)])

panels = [
    # Latest values, with the selected range as a sparkline.
    stat("Readiness", daily("oura_readiness_score"), (0, 0, 4, 5), interval="1d",
         thresholds=SCORE_STEPS),
    stat("Sleep score", daily("oura_daily_sleep_score"), (4, 0, 4, 5), interval="1d",
         thresholds=SCORE_STEPS),
    stat("Activity", daily("oura_activity_score"), (8, 0, 4, 5), interval="1d",
         thresholds=SCORE_STEPS),
    stat("Sleep last night", daily("oura_sleep_total_seconds", NIGHT), (12, 0, 4, 5),
         interval="1d", unit="s", decimals=1,
         thresholds=[(None, RED), (6 * 3600, ORANGE), (7 * 3600, GREEN)]),
    stat("Night HRV", daily("oura_sleep_average_hrv_ms", NIGHT), (16, 0, 4, 5), interval="1d",
         unit="ms", thresholds=[(None, PURPLE)]),
    stat("Lowest heart rate", daily("oura_sleep_lowest_heart_rate_bpm", NIGHT), (20, 0, 4, 5),
         interval="1d", unit="bpm", thresholds=[(None, HEART)]),

    stat("Steps", daily("oura_activity_steps"), (0, 5, 4, 4), interval="1d",
         thresholds=[(None, ORANGE), (7500, YELLOW), (10000, GREEN)]),
    stat("Temperature", daily("oura_readiness_temperature_deviation_celsius"), (4, 5, 4, 4),
         interval="1d", unit="celsius", decimals=2,
         description="Deviation from your baseline body temperature.",
         thresholds=[(None, BLUE), (-0.5, GREEN), (0.5, ORANGE), (1, RED)]),
    stat("SpO2", daily("oura_spo2_average_percent"), (8, 5, 4, 4), interval="1d", unit="percent",
         decimals=1, thresholds=[(None, RED), (90, ORANGE), (95, GREEN)]),
    stat("Daytime stress", daily("oura_stress_day_summary"), (12, 5, 4, 4), interval="1d",
         mappings=STRESS_NAMES, sparkline=False),
    stat("Resilience", daily("oura_resilience_level"), (16, 5, 4, 4), interval="1d",
         mappings=RESILIENCE_NAMES, sparkline=False),
    stat("Ring battery", f"last_over_time(oura_ring_battery_percent{{{P}}}[1d])", (20, 5, 4, 4),
         interval="1h", time_from="7d", unit="percent",
         thresholds=[(None, RED), (20, ORANGE), (40, GREEN)]),

    row("Scores", 9),
    timeseries("Daily scores", queries(
        (daily("oura_readiness_score"), "Readiness"),
        (daily("oura_daily_sleep_score"), "Sleep"),
        (daily("oura_activity_score"), "Activity"),
    ), (0, 10, 24, 8), interval="1d", soft_min=50, max=100, legend_calcs=["mean", "min", "max"],
        overrides=colors({"Readiness": PURPLE, "Sleep": BLUE, "Activity": ORANGE})),
    status_history("Readiness contributors", [q(daily("oura_readiness_contributor_score"),
                                                "{{contributor}}")],
                   (0, 18, 12, 8), names=READINESS),
    status_history("Sleep contributors", [q(daily("oura_daily_sleep_contributor_score"),
                                            "{{contributor}}")],
                   (12, 18, 12, 8), names=SLEEP),

    row("Sleep", 26),
    timeseries("Sleep stages per night", queries(
        (daily("oura_sleep_deep_seconds", NIGHT), "deep"),
        (daily("oura_sleep_rem_seconds", NIGHT), "REM"),
        (daily("oura_sleep_light_seconds", NIGHT), "light"),
        (daily("oura_sleep_awake_seconds", NIGHT), "awake"),
    ), (0, 27, 16, 9), style=STACKED, unit="s", interval="1d", legend_calcs=["mean"],
        overrides=colors(STAGES)),
    timeseries("Efficiency and latency", queries(
        (daily("oura_sleep_efficiency_percent", NIGHT), "efficiency"),
        (daily("oura_sleep_latency_seconds", NIGHT), "time to fall asleep"),
    ), (16, 27, 8, 9), interval="1d", legend_calcs=["mean"], overrides=[
        override("efficiency", unit="percent", color=fixed(GREEN), max=100),
        override("time to fall asleep", unit="s", color=fixed(YELLOW),
                 custom__axisPlacement="right", custom__drawStyle="bars",
                 custom__fillOpacity=40, custom__lineWidth=0),
    ]),
    timeseries("Bedtime and wake-up", queries(
        (clock(daily("oura_sleep_bedtime_start_timestamp_seconds", NIGHT)), "went to bed"),
        (clock(daily("oura_sleep_bedtime_end_timestamp_seconds", NIGHT)), "woke up"),
        (f"max({daily('oura_sleep_time_window_start_offset_seconds')}) / 3600", "ideal bedtime from"),
        (f"max({daily('oura_sleep_time_window_end_offset_seconds')}) / 3600", "ideal bedtime until"),
    ), (0, 36, 12, 8), style={**THIN, "lineInterpolation": "linear"}, interval="1d",
        mappings=clock_names(),
        description="Times in the time zone chosen at the top of the dashboard.",
        overrides=[
            *colors({"went to bed": PURPLE, "woke up": YELLOW}),
            override("ideal bedtime from", color=fixed(GREY), custom__showPoints="never",
                     custom__lineStyle={"fill": "dash", "dash": [6, 4]}),
            override("ideal bedtime until", color=fixed(GREY), custom__showPoints="never",
                     custom__lineStyle={"fill": "dash", "dash": [6, 4]}),
        ]),
    timeseries("Night heart rate and HRV", queries(
        (daily("oura_sleep_lowest_heart_rate_bpm", NIGHT), "lowest heart rate"),
        (weekly("oura_sleep_lowest_heart_rate_bpm", NIGHT), "lowest heart rate, 7 nights"),
        (daily("oura_sleep_average_hrv_ms", NIGHT), "HRV"),
        (weekly("oura_sleep_average_hrv_ms", NIGHT), "HRV, 7 nights"),
    ), (12, 36, 12, 8), interval="1d", overrides=[
        override("lowest heart rate", unit="bpm", color=fixed(HEART), custom__drawStyle="points",
                 custom__pointSize=4),
        override("lowest heart rate, 7 nights", unit="bpm", color=fixed(HEART)),
        override("HRV", unit="ms", color=fixed(PURPLE), custom__axisPlacement="right",
                 custom__drawStyle="points", custom__pointSize=4),
        override("HRV, 7 nights", unit="ms", color=fixed(PURPLE), custom__axisPlacement="right"),
    ]),
    # One row per night. `offset` moves each night into the last 24 hours, so the rows share a
    # clock and bedtimes line up.
    state_timeline("Sleep stages, last 14 nights", [
        q(f"max(last_over_time(oura_sleep_phase{{{P}}}[5m]{f' offset {night}d' if night else ''}))",
          "Last night" if night == 0 else f"{night + 1} nights", f"N{night}")
        for night in range(14)
    ], (0, 44, 24, 11), interval="5m", time_from="24h", mappings=SLEEP_STAGE_NAMES,
        show_values="never"),
    legend([("Deep", STAGES["deep"]), ("Light", STAGES["light"]), ("REM", STAGES["REM"]),
            ("Awake", STAGES["awake"])], (0, 55, 24, 2)),

    row("Heart and body", 57),
    timeseries("Heart rate", [q(f"avg by (source) (avg_over_time(oura_heart_rate_bpm{{{P}}}[$__interval]))",
                                "{{source}}")],
               (0, 58, 24, 8), style=POINTS, unit="bpm", interval="5m", time_from="3d",
               overrides=colors({"sleep": BLUE, "rest": GREEN, "awake": ORANGE, "workout": RED,
                                 "live": PURPLE, "session": PURPLE})),
    timeseries("Temperature deviation", queries(
        (daily("oura_readiness_temperature_deviation_celsius"), "deviation"),
        (daily("oura_readiness_temperature_trend_deviation_celsius"), "trend"),
    ), (0, 66, 8, 8), interval="1d", unit="celsius", decimals=1, overrides=[
        override("deviation", custom__drawStyle="bars", custom__fillOpacity=80,
                 custom__lineWidth=0, custom__gradientMode="scheme",
                 color={"mode": "thresholds"},
                 thresholds=steps([(None, BLUE), (-0.5, GREEN), (0.5, ORANGE), (1, RED)])),
        override("trend", color=fixed(GREY)),
    ]),
    timeseries("Breathing", queries(
        (daily("oura_spo2_average_percent"), "SpO2"),
        (daily("oura_sleep_average_breath_per_minute", NIGHT), "breaths per minute"),
        (daily("oura_spo2_breathing_disturbance_index"), "disturbances per hour"),
    ), (8, 66, 8, 8), interval="1d", overrides=[
        override("SpO2", unit="percent", color=fixed(BLUE), custom__axisSoftMin=90),
        override("breaths per minute", color=fixed(GREEN), custom__axisPlacement="right"),
        override("disturbances per hour", color=fixed(ORANGE), custom__axisPlacement="right",
                 custom__drawStyle="bars", custom__fillOpacity=40, custom__lineWidth=0),
    ]),
    timeseries("Cardiovascular age", queries(
        (daily("oura_cardiovascular_age_years"), "cardiovascular age"),
        (daily("oura_cardiovascular_pulse_wave_velocity_meters_per_second"), "pulse wave velocity"),
    ), (16, 66, 8, 8), interval="1d", overrides=[
        override("cardiovascular age", unit="y", color=fixed(PURPLE), decimals=0),
        override("pulse wave velocity", unit="velocityms", color=fixed(GREY),
                 custom__axisPlacement="right"),
    ]),

    row("Activity", 74),
    timeseries("Steps", [q(daily("oura_activity_steps"), "steps")], (0, 75, 12, 8),
               style=BARS, interval="1d", legend_calcs=["mean"], color=fixed(ORANGE),
               thresholds=[(None, "transparent"), (10000, GREEN)], threshold_style="dashed"),
    timeseries("Active energy", queries(
        (daily("oura_activity_active_kcal"), "active"),
        (daily("oura_activity_target_kcal"), "target"),
    ), (12, 75, 12, 8), interval="1d", unit="kcal", legend_calcs=["mean"], overrides=[
        override("active", custom__drawStyle="bars", custom__fillOpacity=80,
                 custom__lineWidth=0, color=fixed(ORANGE)),
        override("target", color=fixed(GREY), custom__lineStyle={"fill": "dash", "dash": [6, 4]},
                 custom__fillOpacity=0, custom__lineInterpolation="stepAfter"),
    ]),
    timeseries("Time per activity level", queries(
        (daily("oura_activity_high_seconds"), "high"),
        (daily("oura_activity_medium_seconds"), "medium"),
        (daily("oura_activity_low_seconds"), "low"),
    ), (0, 83, 12, 8), style=STACKED, unit="s", interval="1d", legend_calcs=["mean"],
        overrides=colors({"high": RED, "medium": ORANGE, "low": YELLOW})),
    status_history("Activity contributors", [q(daily("oura_activity_contributor_score"),
                                               "{{contributor}}")],
                   (12, 83, 12, 8), names=ACTIVITY),
    state_timeline("Activity level, last 24 hours",
                   [q(f"last_over_time(oura_activity_class{{{P}}}[5m])", "level")],
                   (0, 91, 24, 4), interval="5m", time_from="24h", mappings=ACTIVITY_LEVEL_NAMES),
    timeseries("MET, last 24 hours", [q(f"max_over_time(oura_activity_met{{{P}}}[$__interval])",
                                        "MET")],
               (0, 95, 24, 6), interval="1m", time_from="24h", color=fixed(ORANGE),
               style={**LINE, "lineInterpolation": "linear", "lineWidth": 1, "fillOpacity": 25,
                      "spanNulls": False}),

    row("Stress, resilience and ring", 101),
    timeseries("Stress and recovery", queries(
        (daily("oura_stress_recovery_high_seconds"), "recovery"),
        (daily("oura_stress_high_seconds"), "stress"),
    ), (0, 102, 12, 8), style=BARS, unit="s", interval="1d", legend_calcs=["mean"],
        description="Time spent in high recovery (up) and high stress (down) each day.",
        overrides=[override("recovery", color=fixed(GREEN)),
                   override("stress", color=fixed(ORANGE), custom__transform="negative-Y")]),
    state_timeline("Daytime stress", [q(daily("oura_stress_day_summary"), "day")],
                   (12, 102, 12, 4), interval="1d", mappings=STRESS_NAMES),
    state_timeline("Resilience", [q(daily("oura_resilience_level"), "level")],
                   (12, 106, 12, 4), interval="1d", mappings=RESILIENCE_NAMES),
    status_history("Resilience contributors", [q(daily("oura_resilience_contributor_score"),
                                                 "{{contributor}}")],
                   (0, 110, 12, 6), names=RESILIENCE,
                   # These sit around 40 to 65, lower than the other contributors.
                   scale=(20, 80)),
    # The ring reports its battery every 30 to 60 minutes.
    timeseries("Ring battery", [q(f"last_over_time(oura_ring_battery_percent{{{P}}}[1h])",
                                  "battery")],
               (12, 110, 12, 6), interval="30m", time_from="7d", unit="percent", min=0, max=100,
               color={"mode": "thresholds"}, thresholds=[(None, RED), (20, ORANGE), (40, GREEN)],
               style={**LINE, "gradientMode": "scheme", "fillOpacity": 20,
                      "lineInterpolation": "linear", "spanNulls": 3 * 3600 * 1000}),
]

dashboard = {
    "uid": "oura",
    "title": "Oura",
    "tags": ["oura"],
    "schemaVersion": 41,
    "editable": True,
    "graphTooltip": 1,
    "refresh": "5m",
    "time": {"from": "now-30d", "to": "now"},
    "timezone": "browser",
    "templating": {"list": [
        {"name": "datasource", "label": "Data source", "type": "datasource", "query": "prometheus",
         "current": {}, "hide": 0, "refresh": 1},
        {"name": "person", "label": "Person", "type": "query", "datasource": DS,
         "query": {"query": "label_values(oura_readiness_score, person)", "refId": "person"},
         "definition": "label_values(oura_readiness_score, person)", "refresh": 2, "current": {}},
        {"name": "timezone", "label": "Time zone", "type": "textbox", "query": "Europe/Helsinki",
         "current": {"text": "Europe/Helsinki", "value": "Europe/Helsinki"},
         "description": "The person's time zone, for bedtimes."},
    ]},
    "panels": panels,
}

with open(sys.argv[1], "w") as file:
    json.dump(dashboard, file, indent=2)
    file.write("\n")
