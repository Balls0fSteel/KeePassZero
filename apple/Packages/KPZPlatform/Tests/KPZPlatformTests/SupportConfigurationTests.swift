import Testing

@testable import KPZPlatform

@Test func supportProductSettingParses() {
    #expect(SupportConfiguration.parse(nil).isEmpty)
    #expect(SupportConfiguration.parse("").isEmpty)
    #expect(SupportConfiguration.parse("  \n ").isEmpty)
    #expect(SupportConfiguration.parse("$(KPZ_SUPPORT_PRODUCTS)").isEmpty)
    #expect(SupportConfiguration.parse("a.one  a.two\ta.one") == ["a.one", "a.two"])
}
