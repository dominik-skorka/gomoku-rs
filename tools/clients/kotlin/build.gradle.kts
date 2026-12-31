// A program with the generated client, which check.sh copies to src/.
plugins {
    kotlin("jvm") version "2.4.20"
    application
}

repositories { mavenCentral() }

// What the generated client needs, with the versions of its own build file.
dependencies {
    implementation(kotlin("reflect"))
    implementation("com.squareup.moshi:moshi-kotlin:1.15.2")
    implementation("com.squareup.moshi:moshi-adapters:1.15.2")
    implementation("com.squareup.okhttp3:okhttp:5.4.0")
}

application { mainClass = "MainKt" }
